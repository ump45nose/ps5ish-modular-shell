using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Net.Http;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace ModularShell.Standalone
{
    /// <summary>单游戏奖杯缓存持久化模型（位于 &lt;UserDataRoot&gt;/standalone/trophies/&lt;appid&gt;.json）。</summary>
    public sealed class TrophyCacheEntry
    {
        public const int CurrentSchema = 1;

        public int Schema { get; set; } = CurrentSchema;
        public ulong AppId { get; set; }
        public DateTime FetchedAtUtc { get; set; }
        public TrophyData Data { get; set; } = new TrophyData();
    }

    /// <summary>
    /// Steam 奖杯直连数据服务：聚合玩家成就、游戏成就定义（中文/隐藏/图标）与全服解锁率，
    /// 按明确稀有度规则映射金/银/铜及白金状态，并以原子文件缓存支持离线回退与请求节流。
    /// </summary>
    public sealed class SteamTrophyService : ITrophyDataProvider, IDisposable
    {
        public static readonly TimeSpan DefaultCacheTtl = TimeSpan.FromMinutes(15);
        public static readonly TimeSpan DefaultMinRefreshInterval = TimeSpan.FromSeconds(30);
        public const double GoldMaxPercent = 5.0;
        public const double SilverMaxPercent = 20.0;

        private const long MaxCacheBytes = 8 * 1024 * 1024;
        private const string PlayerAchievementsEndpoint = "https://api.steampowered.com/ISteamUserStats/GetPlayerAchievements/v0001/";
        private const string SchemaEndpoint = "https://api.steampowered.com/ISteamUserStats/GetSchemaForGame/v2/";
        private const string GlobalPercentagesEndpoint = "https://api.steampowered.com/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v0002/";

        private static readonly HttpClient SharedHttpClient = new HttpClient
        {
            Timeout = TimeSpan.FromSeconds(20)
        };

        private static readonly JsonSerializerOptions WriteOptions = new JsonSerializerOptions
        {
            WriteIndented = true,
            PropertyNamingPolicy = JsonNamingPolicy.CamelCase
        };

        private static readonly JsonSerializerOptions ReadOptions = new JsonSerializerOptions
        {
            PropertyNameCaseInsensitive = true,
            ReadCommentHandling = JsonCommentHandling.Skip,
            AllowTrailingCommas = true
        };

        private readonly Func<(string? ApiKey, string? SteamId64)> credentialsProvider;
        private readonly string trophiesDirectory;
        private readonly HttpClient? customHttpClient;
        private readonly Func<DateTime> utcNow;
        private readonly TimeSpan cacheTtl;
        private readonly TimeSpan minRefreshInterval;
        private readonly ConcurrentDictionary<ulong, DateTime> lastNetworkFetchByApp = new ConcurrentDictionary<ulong, DateTime>();
        private readonly ConcurrentDictionary<ulong, object> fileLocks = new ConcurrentDictionary<ulong, object>();
        private readonly object diagnosticGate = new object();
        private string? lastDiagnostic;
        private bool disposed;

        public SteamTrophyService(
            Func<(string? ApiKey, string? SteamId64)> credentialsProvider,
            string userDataRoot,
            HttpMessageHandler? httpHandler = null,
            Func<DateTime>? utcNow = null,
            TimeSpan? cacheTtl = null,
            TimeSpan? minRefreshInterval = null)
        {
            if (credentialsProvider == null)
                throw new ArgumentNullException(nameof(credentialsProvider));
            if (string.IsNullOrWhiteSpace(userDataRoot))
                throw new ArgumentException("用户数据目录不能为空。", nameof(userDataRoot));

            this.credentialsProvider = credentialsProvider;
            trophiesDirectory = Path.Combine(userDataRoot, "standalone", "trophies");
            customHttpClient = httpHandler != null
                ? new HttpClient(httpHandler, disposeHandler: false) { Timeout = TimeSpan.FromSeconds(20) }
                : null;
            this.utcNow = utcNow ?? (() => DateTime.UtcNow);
            this.cacheTtl = cacheTtl.HasValue && cacheTtl.Value >= TimeSpan.Zero ? cacheTtl.Value : DefaultCacheTtl;
            this.minRefreshInterval = minRefreshInterval.HasValue && minRefreshInterval.Value >= TimeSpan.Zero
                ? minRefreshInterval.Value
                : DefaultMinRefreshInterval;
        }

        public SteamTrophyService(
            string? apiKey,
            string? steamId64,
            string userDataRoot,
            HttpMessageHandler? httpHandler = null,
            Func<DateTime>? utcNow = null,
            TimeSpan? cacheTtl = null,
            TimeSpan? minRefreshInterval = null)
            : this(() => (apiKey, steamId64), userDataRoot, httpHandler, utcNow, cacheTtl, minRefreshInterval)
        {
        }

        /// <summary>最近一次拉取或缓存回退的诊断信息；正常时为 null。</summary>
        public string? LastDiagnostic
        {
            get { lock (diagnosticGate) { return lastDiagnostic; } }
        }

        public string GetCachePath(ulong appId)
        {
            return Path.Combine(trophiesDirectory, appId.ToString(CultureInfo.InvariantCulture) + ".json");
        }

        /// <summary>解析 Steam 游戏的正整数 AppID；非 Steam 游戏或无法解析返回 false。</summary>
        public static bool TryResolveSteamAppId(GameItem? item, out ulong appId)
        {
            appId = 0;
            if (item == null)
                return false;

            bool isSteam = string.Equals(item.Platform, "Steam", StringComparison.OrdinalIgnoreCase)
                || string.Equals(item.Provider, "steam", StringComparison.OrdinalIgnoreCase);
            if (!isSteam)
                return false;

            if (TryParsePositiveAppId(item.SourceId, out appId))
                return true;
            if (TryParsePositiveAppId(item.ItemId, out appId))
                return true;

            return false;
        }

        /// <summary>按全服解锁率分级：&lt;= 5% 金，&lt;= 20% 银，其余及缺失默认铜。</summary>
        public static string ClassifyRarityTier(double? globalPercent)
        {
            if (!globalPercent.HasValue || double.IsNaN(globalPercent.Value) || double.IsInfinity(globalPercent.Value))
                return "Bronze";
            if (globalPercent.Value <= GoldMaxPercent)
                return "Gold";
            if (globalPercent.Value <= SilverMaxPercent)
                return "Silver";
            return "Bronze";
        }

        public bool CanProvide(GameItem? item)
        {
            if (disposed || !TryResolveSteamAppId(item, out ulong appId))
                return false;

            var credentials = credentialsProvider();
            if (!string.IsNullOrWhiteSpace(credentials.ApiKey) && !string.IsNullOrWhiteSpace(credentials.SteamId64))
                return true;

            return File.Exists(GetCachePath(appId));
        }

        public async Task<TrophyData> GetTrophiesAsync(GameItem? item, bool forceRefresh, CancellationToken token)
        {
            token.ThrowIfCancellationRequested();

            if (disposed || !TryResolveSteamAppId(item, out ulong appId))
                return CreateUnavailable(item?.SourceId ?? item?.ItemId ?? string.Empty);

            DateTime now = NormalizeUtc(utcNow());
            TrophyCacheEntry? cached = TryReadCache(appId);

            if (!forceRefresh && cached != null && IsWithinDuration(now, cached.FetchedAtUtc, cacheTtl))
            {
                SetDiagnostic(null);
                return CloneTrophyData(cached.Data);
            }

            if (forceRefresh
                && cached != null
                && lastNetworkFetchByApp.TryGetValue(appId, out DateTime lastFetchUtc)
                && IsWithinDuration(now, lastFetchUtc, minRefreshInterval))
            {
                SetDiagnostic("奖杯刷新已节流，返回本地缓存数据。");
                return CloneTrophyData(cached.Data);
            }

            var credentials = credentialsProvider();
            string apiKey = (credentials.ApiKey ?? string.Empty).Trim();
            string steamId64 = (credentials.SteamId64 ?? string.Empty).Trim();
            if (string.IsNullOrWhiteSpace(apiKey) || string.IsNullOrWhiteSpace(steamId64))
            {
                if (cached != null)
                {
                    SetDiagnostic("未配置 Steam 凭据，返回本地缓存奖杯数据。");
                    return CloneTrophyData(cached.Data);
                }

                SetDiagnostic("未配置 Steam Web API Key 或 SteamID64。");
                return CreateUnavailable(appId.ToString(CultureInfo.InvariantCulture));
            }

            try
            {
                TrophyData fresh = await FetchAndMergeAsync(appId, apiKey, steamId64, token).ConfigureAwait(false);
                DateTime fetchedAt = NormalizeUtc(utcNow());
                lastNetworkFetchByApp[appId] = fetchedAt;
                TryWriteCache(appId, fetchedAt, fresh);
                SetDiagnostic(null);
                return CloneTrophyData(fresh);
            }
            catch (OperationCanceledException) when (token.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex)
            {
                SetDiagnostic("Steam 奖杯请求失败：" + SteamScanner.RedactSensitiveText(ex.Message, apiKey));
                if (cached != null)
                    return CloneTrophyData(cached.Data);

                return CreateUnavailable(appId.ToString(CultureInfo.InvariantCulture));
            }
        }

        public void Dispose()
        {
            if (disposed)
                return;
            disposed = true;
            customHttpClient?.Dispose();
        }

        private async Task<TrophyData> FetchAndMergeAsync(
            ulong appId,
            string apiKey,
            string steamId64,
            CancellationToken token)
        {
            HttpClient client = customHttpClient ?? SharedHttpClient;
            string appIdText = appId.ToString(CultureInfo.InvariantCulture);
            string escapedKey = Uri.EscapeDataString(apiKey);
            string escapedSteamId = Uri.EscapeDataString(steamId64);

            string playerUrl = PlayerAchievementsEndpoint
                + "?appid=" + appIdText
                + "&key=" + escapedKey
                + "&steamid=" + escapedSteamId
                + "&l=schinese";

            string schemaUrl = SchemaEndpoint
                + "?appid=" + appIdText
                + "&key=" + escapedKey
                + "&l=schinese";

            string globalUrl = GlobalPercentagesEndpoint
                + "?gameid=" + appIdText;

            Task<string> playerTask = FetchStringRequiredAsync(client, playerUrl, apiKey, token);
            Task<string> schemaTask = FetchStringRequiredAsync(client, schemaUrl, apiKey, token);
            Task<Dictionary<string, double>?> globalTask = FetchGlobalPercentagesBestEffortAsync(client, globalUrl, token);

            await Task.WhenAll(playerTask, schemaTask, globalTask).ConfigureAwait(false);

            List<PlayerAchievementRecord> playerRecords = ParsePlayerAchievements(await playerTask.ConfigureAwait(false));
            List<SchemaAchievementRecord> schemaRecords = ParseSchemaAchievements(await schemaTask.ConfigureAwait(false));
            Dictionary<string, double>? globalPercentages = await globalTask.ConfigureAwait(false);

            return MergeTrophyData(appIdText, playerRecords, schemaRecords, globalPercentages);
        }

        private static async Task<string> FetchStringRequiredAsync(
            HttpClient client,
            string url,
            string apiKey,
            CancellationToken token)
        {
            try
            {
                using var response = await client.GetAsync(url, token).ConfigureAwait(false);
                if (!response.IsSuccessStatusCode)
                {
                    throw new HttpRequestException(
                        $"HTTP {(int)response.StatusCode} ({response.ReasonPhrase ?? response.StatusCode.ToString()})",
                        null,
                        response.StatusCode);
                }
                return await response.Content.ReadAsStringAsync(token).ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (token.IsCancellationRequested)
            {
                throw;
            }
            catch (HttpRequestException ex) when (ex.StatusCode.HasValue)
            {
                throw new HttpRequestException(
                    SteamScanner.RedactSensitiveText(ex.Message, apiKey),
                    null,
                    ex.StatusCode);
            }
            catch (Exception ex)
            {
                throw new HttpRequestException(
                    $"{ex.GetType().Name}: {SteamScanner.RedactSensitiveText(ex.Message, apiKey)}");
            }
        }

        private static async Task<Dictionary<string, double>?> FetchGlobalPercentagesBestEffortAsync(
            HttpClient client,
            string url,
            CancellationToken token)
        {
            try
            {
                using var response = await client.GetAsync(url, token).ConfigureAwait(false);
                if (!response.IsSuccessStatusCode)
                    return null;
                string payload = await response.Content.ReadAsStringAsync(token).ConfigureAwait(false);
                return ParseGlobalPercentages(payload);
            }
            catch (OperationCanceledException) when (token.IsCancellationRequested)
            {
                throw;
            }
            catch
            {
                return null;
            }
        }

        private static List<PlayerAchievementRecord> ParsePlayerAchievements(string payload)
        {
            using var doc = JsonDocument.Parse(payload);
            if (!TryGetPropertyIgnoreCase(doc.RootElement, "playerstats", out JsonElement stats)
                || stats.ValueKind != JsonValueKind.Object)
            {
                throw new InvalidDataException("Steam 玩家成就响应缺少 playerstats 节点。");
            }

            if (TryGetPropertyIgnoreCase(stats, "success", out JsonElement successElem)
                && !ReadBool(successElem, defaultValue: false))
            {
                string error = TryGetString(stats, "error") ?? "Steam 返回 success=false";
                throw new InvalidDataException(error);
            }

            var results = new List<PlayerAchievementRecord>();
            if (!TryGetPropertyIgnoreCase(stats, "achievements", out JsonElement array)
                || array.ValueKind != JsonValueKind.Array)
            {
                return results;
            }

            foreach (JsonElement element in array.EnumerateArray())
            {
                if (element.ValueKind != JsonValueKind.Object)
                    continue;

                string? apiName = TryGetString(element, "apiname");
                if (string.IsNullOrWhiteSpace(apiName))
                    continue;

                bool unlocked = TryGetPropertyIgnoreCase(element, "achieved", out JsonElement achievedElem)
                    && ReadBool(achievedElem, defaultValue: false);

                DateTime? unlockTimeUtc = null;
                if (unlocked
                    && TryGetPropertyIgnoreCase(element, "unlocktime", out JsonElement timeElem)
                    && TryReadInt64(timeElem, out long unixSeconds)
                    && unixSeconds > 0)
                {
                    unlockTimeUtc = DateTimeOffset.FromUnixTimeSeconds(unixSeconds).UtcDateTime;
                }

                results.Add(new PlayerAchievementRecord
                {
                    ApiName = apiName.Trim(),
                    Unlocked = unlocked,
                    UnlockTimeUtc = unlockTimeUtc,
                    Name = TryGetString(element, "name"),
                    Description = TryGetString(element, "description")
                });
            }

            return results;
        }

        private static List<SchemaAchievementRecord> ParseSchemaAchievements(string payload)
        {
            using var doc = JsonDocument.Parse(payload);
            var results = new List<SchemaAchievementRecord>();

            if (!TryGetPropertyIgnoreCase(doc.RootElement, "game", out JsonElement game)
                || game.ValueKind != JsonValueKind.Object)
            {
                return results;
            }

            if (!TryGetPropertyIgnoreCase(game, "availableGameStats", out JsonElement stats)
                || stats.ValueKind != JsonValueKind.Object)
            {
                return results;
            }

            if (!TryGetPropertyIgnoreCase(stats, "achievements", out JsonElement array)
                || array.ValueKind != JsonValueKind.Array)
            {
                return results;
            }

            foreach (JsonElement element in array.EnumerateArray())
            {
                if (element.ValueKind != JsonValueKind.Object)
                    continue;

                string? apiName = TryGetString(element, "name");
                if (string.IsNullOrWhiteSpace(apiName))
                    continue;

                bool hidden = TryGetPropertyIgnoreCase(element, "hidden", out JsonElement hiddenElem)
                    && ReadBool(hiddenElem, defaultValue: false);

                results.Add(new SchemaAchievementRecord
                {
                    ApiName = apiName.Trim(),
                    DisplayName = TryGetString(element, "displayName"),
                    Description = TryGetString(element, "description"),
                    Hidden = hidden,
                    Icon = TryGetString(element, "icon"),
                    IconGray = TryGetString(element, "icongray")
                });
            }

            return results;
        }

        private static Dictionary<string, double> ParseGlobalPercentages(string payload)
        {
            var result = new Dictionary<string, double>(StringComparer.OrdinalIgnoreCase);
            using var doc = JsonDocument.Parse(payload);

            if (!TryGetPropertyIgnoreCase(doc.RootElement, "achievementpercentages", out JsonElement root)
                || root.ValueKind != JsonValueKind.Object)
            {
                return result;
            }

            if (!TryGetPropertyIgnoreCase(root, "achievements", out JsonElement array)
                || array.ValueKind != JsonValueKind.Array)
            {
                return result;
            }

            foreach (JsonElement element in array.EnumerateArray())
            {
                if (element.ValueKind != JsonValueKind.Object)
                    continue;

                string? name = TryGetString(element, "name");
                if (string.IsNullOrWhiteSpace(name))
                    continue;

                if (TryGetPropertyIgnoreCase(element, "percent", out JsonElement pctElem)
                    && TryReadDouble(pctElem, out double pct)
                    && !double.IsNaN(pct)
                    && !double.IsInfinity(pct)
                    && pct >= 0.0
                    && pct <= 100.0)
                {
                    result[name.Trim()] = pct;
                }
            }

            return result;
        }

        private static TrophyData MergeTrophyData(
            string gameKey,
            List<PlayerAchievementRecord> playerRecords,
            List<SchemaAchievementRecord> schemaRecords,
            Dictionary<string, double>? globalPercentages)
        {
            var playerByApi = new Dictionary<string, PlayerAchievementRecord>(StringComparer.OrdinalIgnoreCase);
            foreach (var rec in playerRecords)
            {
                if (!playerByApi.ContainsKey(rec.ApiName))
                    playerByApi[rec.ApiName] = rec;
            }

            var items = new List<TrophyItemData>(Math.Max(schemaRecords.Count, playerRecords.Count));
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

            // 按游戏 Schema 默认顺序合并成就
            foreach (var schema in schemaRecords)
            {
                if (!seen.Add(schema.ApiName))
                    continue;

                playerByApi.TryGetValue(schema.ApiName, out var player);
                items.Add(BuildMergedItem(schema.ApiName, player, schema, globalPercentages));
            }

            // 若玩家列表含 Schema 未覆盖项，保留之不丢失
            foreach (var player in playerRecords)
            {
                if (!seen.Add(player.ApiName))
                    continue;

                items.Add(BuildMergedItem(player.ApiName, player, null, globalPercentages));
            }

            int total = items.Count;
            int unlocked = 0;
            int gold = 0;
            int silver = 0;
            int bronze = 0;

            foreach (var item in items)
            {
                if (!item.Unlocked)
                    continue;

                unlocked++;
                if (string.Equals(item.Tier, "Gold", StringComparison.OrdinalIgnoreCase))
                    gold++;
                else if (string.Equals(item.Tier, "Silver", StringComparison.OrdinalIgnoreCase))
                    silver++;
                else
                    bronze++;
            }

            return new TrophyData
            {
                GameKey = gameKey,
                Available = total > 0,
                Platinum = total > 0 && unlocked == total,
                Unlocked = unlocked,
                Total = total,
                Gold = gold,
                Silver = silver,
                Bronze = bronze,
                Items = items.ToArray()
            };
        }

        private static TrophyItemData BuildMergedItem(
            string apiName,
            PlayerAchievementRecord? player,
            SchemaAchievementRecord? schema,
            Dictionary<string, double>? globalPercentages)
        {
            bool unlocked = player != null && player.Unlocked;

            double? globalPercent = null;
            if (globalPercentages != null && globalPercentages.TryGetValue(apiName, out double pct))
                globalPercent = pct;

            string tier = ClassifyRarityTier(globalPercent);

            string name = !string.IsNullOrWhiteSpace(schema?.DisplayName)
                ? schema!.DisplayName!.Trim()
                : (!string.IsNullOrWhiteSpace(player?.Name) ? player!.Name!.Trim() : apiName);

            string description = !string.IsNullOrWhiteSpace(schema?.Description)
                ? schema!.Description!.Trim()
                : (!string.IsNullOrWhiteSpace(player?.Description) ? player!.Description!.Trim() : string.Empty);

            string? iconUrl = unlocked
                ? FirstNonEmpty(schema?.Icon, schema?.IconGray)
                : FirstNonEmpty(schema?.IconGray, schema?.Icon);

            return new TrophyItemData
            {
                ApiName = apiName,
                Name = name,
                Description = description,
                Unlocked = unlocked,
                Hidden = schema != null && schema.Hidden,
                UnlockTimeUtc = unlocked ? player?.UnlockTimeUtc : null,
                GlobalPercent = globalPercent,
                IconUrl = iconUrl,
                Tier = tier
            };
        }

        private TrophyCacheEntry? TryReadCache(ulong appId)
        {
            string path = GetCachePath(appId);
            object gate = fileLocks.GetOrAdd(appId, _ => new object());

            lock (gate)
            {
                if (!File.Exists(path))
                    return null;

                try
                {
                    var info = new FileInfo(path);
                    if (info.Length <= 0 || info.Length > MaxCacheBytes)
                        return null;

                    string json = File.ReadAllText(path, Encoding.UTF8);
                    using (var doc = JsonDocument.Parse(json, new JsonDocumentOptions { CommentHandling = JsonCommentHandling.Skip, AllowTrailingCommas = true }))
                    {
                        if (doc.RootElement.ValueKind != JsonValueKind.Object)
                            return null;

                        if (!TryGetPropertyIgnoreCase(doc.RootElement, "schema", out JsonElement schemaElem)
                            || schemaElem.ValueKind != JsonValueKind.Number
                            || !schemaElem.TryGetInt32(out int schema)
                            || schema != TrophyCacheEntry.CurrentSchema)
                        {
                            return null;
                        }
                    }

                    var entry = JsonSerializer.Deserialize<TrophyCacheEntry>(json, ReadOptions);
                    if (entry == null || entry.Data == null)
                        return null;

                    entry.FetchedAtUtc = NormalizeUtc(entry.FetchedAtUtc);
                    entry.Data = NormalizeTrophyData(entry.Data, appId.ToString(CultureInfo.InvariantCulture));
                    return entry;
                }
                catch
                {
                    return null;
                }
            }
        }

        private void TryWriteCache(ulong appId, DateTime fetchedAtUtc, TrophyData data)
        {
            string path = GetCachePath(appId);
            object gate = fileLocks.GetOrAdd(appId, _ => new object());

            lock (gate)
            {
                string? directory = Path.GetDirectoryName(path);
                if (!string.IsNullOrWhiteSpace(directory))
                    Directory.CreateDirectory(directory);

                string temporary = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
                string backup = path + ".bak";

                try
                {
                    var entry = new TrophyCacheEntry
                    {
                        Schema = TrophyCacheEntry.CurrentSchema,
                        AppId = appId,
                        FetchedAtUtc = NormalizeUtc(fetchedAtUtc),
                        Data = CloneTrophyData(data)
                    };

                    string payload = JsonSerializer.Serialize(entry, WriteOptions);
                    using (var stream = new FileStream(temporary, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                    using (var writer = new StreamWriter(stream, new UTF8Encoding(false)))
                    {
                        writer.Write(payload);
                        writer.Flush();
                        stream.Flush(true);
                    }

                    if (File.Exists(path))
                        File.Replace(temporary, path, backup, ignoreMetadataErrors: true);
                    else
                        File.Move(temporary, path);
                }
                catch
                {
                    // 缓存落盘失败不阻断已获取的内存数据返回
                }
                finally
                {
                    if (File.Exists(temporary))
                    {
                        try { File.Delete(temporary); } catch { }
                    }
                }
            }
        }

        private void SetDiagnostic(string? diagnostic)
        {
            lock (diagnosticGate)
            {
                lastDiagnostic = diagnostic;
            }
        }

        private static bool TryParsePositiveAppId(string? text, out ulong appId)
        {
            appId = 0;
            if (string.IsNullOrWhiteSpace(text))
                return false;
            return ulong.TryParse(text.Trim(), NumberStyles.None, CultureInfo.InvariantCulture, out appId) && appId > 0;
        }

        private static bool IsWithinDuration(DateTime nowUtc, DateTime referenceUtc, TimeSpan duration)
        {
            if (duration <= TimeSpan.Zero)
                return false;
            TimeSpan elapsed = nowUtc - NormalizeUtc(referenceUtc);
            return elapsed >= TimeSpan.Zero && elapsed < duration;
        }

        private static DateTime NormalizeUtc(DateTime value)
        {
            if (value.Kind == DateTimeKind.Utc)
                return value;
            if (value.Kind == DateTimeKind.Unspecified)
                return DateTime.SpecifyKind(value, DateTimeKind.Utc);
            return value.ToUniversalTime();
        }

        private static TrophyData CreateUnavailable(string gameKey)
        {
            return new TrophyData
            {
                GameKey = gameKey ?? string.Empty,
                Available = false,
                Platinum = false,
                Unlocked = 0,
                Total = 0,
                Gold = 0,
                Silver = 0,
                Bronze = 0,
                Items = Array.Empty<TrophyItemData>()
            };
        }

        private static TrophyData NormalizeTrophyData(TrophyData raw, string fallbackKey)
        {
            var items = raw.Items ?? Array.Empty<TrophyItemData>();
            var copyItems = new List<TrophyItemData>(items.Length);
            foreach (var item in items)
            {
                if (item == null)
                    continue;
                copyItems.Add(CloneItem(item));
            }

            return new TrophyData
            {
                GameKey = string.IsNullOrWhiteSpace(raw.GameKey) ? fallbackKey : raw.GameKey,
                Available = raw.Available && raw.Total > 0,
                Platinum = raw.Platinum,
                Unlocked = Math.Max(0, raw.Unlocked),
                Total = Math.Max(0, raw.Total),
                Gold = Math.Max(0, raw.Gold),
                Silver = Math.Max(0, raw.Silver),
                Bronze = Math.Max(0, raw.Bronze),
                Items = copyItems.ToArray()
            };
        }

        private static TrophyData CloneTrophyData(TrophyData source)
        {
            var sourceItems = source.Items ?? Array.Empty<TrophyItemData>();
            var items = new TrophyItemData[sourceItems.Length];
            for (int i = 0; i < sourceItems.Length; i++)
                items[i] = CloneItem(sourceItems[i]);

            return new TrophyData
            {
                GameKey = source.GameKey,
                Available = source.Available,
                Platinum = source.Platinum,
                Unlocked = source.Unlocked,
                Total = source.Total,
                Gold = source.Gold,
                Silver = source.Silver,
                Bronze = source.Bronze,
                Items = items
            };
        }

        private static TrophyItemData CloneItem(TrophyItemData source)
        {
            return new TrophyItemData
            {
                ApiName = source.ApiName,
                Name = source.Name,
                Description = source.Description,
                Unlocked = source.Unlocked,
                Hidden = source.Hidden,
                UnlockTimeUtc = source.UnlockTimeUtc.HasValue ? NormalizeUtc(source.UnlockTimeUtc.Value) : (DateTime?)null,
                GlobalPercent = source.GlobalPercent,
                IconUrl = source.IconUrl,
                Tier = source.Tier
            };
        }

        private static string? FirstNonEmpty(string? primary, string? fallback)
        {
            if (!string.IsNullOrWhiteSpace(primary))
                return primary.Trim();
            if (!string.IsNullOrWhiteSpace(fallback))
                return fallback.Trim();
            return null;
        }

        private static bool TryGetPropertyIgnoreCase(JsonElement element, string name, out JsonElement value)
        {
            if (element.ValueKind == JsonValueKind.Object)
            {
                if (element.TryGetProperty(name, out value))
                    return true;
                foreach (var property in element.EnumerateObject())
                {
                    if (string.Equals(property.Name, name, StringComparison.OrdinalIgnoreCase))
                    {
                        value = property.Value;
                        return true;
                    }
                }
            }
            value = default;
            return false;
        }

        private static string? TryGetString(JsonElement element, string name)
        {
            if (TryGetPropertyIgnoreCase(element, name, out JsonElement prop) && prop.ValueKind == JsonValueKind.String)
                return prop.GetString();
            return null;
        }

        private static bool ReadBool(JsonElement element, bool defaultValue)
        {
            switch (element.ValueKind)
            {
                case JsonValueKind.True:
                    return true;
                case JsonValueKind.False:
                    return false;
                case JsonValueKind.Number:
                    return element.TryGetInt64(out long number) && number != 0;
                case JsonValueKind.String:
                    string? raw = element.GetString();
                    if (string.Equals(raw, "true", StringComparison.OrdinalIgnoreCase) || raw == "1")
                        return true;
                    if (string.Equals(raw, "false", StringComparison.OrdinalIgnoreCase) || raw == "0")
                        return false;
                    return defaultValue;
                default:
                    return defaultValue;
            }
        }

        private static bool TryReadInt64(JsonElement element, out long value)
        {
            if (element.ValueKind == JsonValueKind.Number && element.TryGetInt64(out value))
                return true;
            if (element.ValueKind == JsonValueKind.String
                && long.TryParse(element.GetString(), NumberStyles.Integer, CultureInfo.InvariantCulture, out value))
            {
                return true;
            }
            value = 0;
            return false;
        }

        private static bool TryReadDouble(JsonElement element, out double value)
        {
            if (element.ValueKind == JsonValueKind.Number && element.TryGetDouble(out value))
                return true;
            if (element.ValueKind == JsonValueKind.String
                && double.TryParse(element.GetString(), NumberStyles.Float | NumberStyles.AllowThousands, CultureInfo.InvariantCulture, out value))
            {
                return true;
            }
            value = 0;
            return false;
        }

        private sealed class PlayerAchievementRecord
        {
            public string ApiName { get; set; } = string.Empty;
            public bool Unlocked { get; set; }
            public DateTime? UnlockTimeUtc { get; set; }
            public string? Name { get; set; }
            public string? Description { get; set; }
        }

        private sealed class SchemaAchievementRecord
        {
            public string ApiName { get; set; } = string.Empty;
            public string? DisplayName { get; set; }
            public string? Description { get; set; }
            public bool Hidden { get; set; }
            public string? Icon { get; set; }
            public string? IconGray { get; set; }
        }
    }
}
