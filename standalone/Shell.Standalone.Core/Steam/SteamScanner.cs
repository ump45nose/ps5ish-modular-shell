using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;

namespace ModularShell.Standalone
{
    /// <summary>Steam Web API 同步返回的已购游戏精简条目。</summary>
    public sealed class RemoteSteamGame
    {
        public string AppId { get; set; } = string.Empty;
        public string Name { get; set; } = string.Empty;
        public ulong PlaytimeSeconds { get; set; }
        public DateTime? LastPlayedUtc { get; set; }
    }

    /// <summary>Steam 本地已安装库扫描与可选远端已购库同步契约。</summary>
    public interface ISteamLibraryScanner
    {
        IReadOnlyList<GameItem> ScanInstalled(string? steamRoot = null);
        Task<IReadOnlyList<RemoteSteamGame>> FetchOwnedAsync(
            string apiKey,
            string steamId64,
            HttpMessageHandler? handler = null,
            CancellationToken token = default);
    }

    /// <summary>Steam 平台扫描器：解析 libraryfolders.vdf 与 appmanifest_*.acf，并支持 Web API 全库同步。</summary>
    public sealed class SteamScanner : ISteamLibraryScanner
    {
        public const string SteamRegistrySubKey = @"Software\Valve\Steam";
        public const string SteamPathValueName = "SteamPath";

        private const int StateFullyInstalledFlag = 4;

        private static readonly Regex QueryKeyPattern = new Regex(
            @"([?&]key=)[^&\s""']+",
            RegexOptions.IgnoreCase | RegexOptions.Compiled);

        private static readonly HttpClient SharedHttpClient = new HttpClient
        {
            Timeout = TimeSpan.FromSeconds(30)
        };

        // 常见非游戏运行时 / 可再发行组件 AppID
        private static readonly HashSet<string> ExcludedToolAppIds = new HashSet<string>(StringComparer.Ordinal)
        {
            "228980",  // Steamworks Common Redistributables
            "1070560", // Steam Linux Runtime 1.0 (scout)
            "1391110", // Steam Linux Runtime 2.0 (soldier)
            "1628350", // Steam Linux Runtime 3.0 (sniper)
            "1826330", // Steam Linux Runtime
            "1493710", // Proton Experimental
            "1580130", // Proton 6.3
            "1887720", // Proton 7.0
            "2180100", // Proton Hotfix
            "2348590", // Proton 8.0
            "2805730"  // Proton 9.0
        };

        private static readonly string[] CoverCandidateTemplates =
        {
            "library_600x900_2x.jpg",
            "library_600x900.jpg",
            "{0}_library_600x900.jpg",
            "header.jpg"
        };

        private static readonly string[] FlatCoverCandidateTemplates =
        {
            "{0}_library_600x900_2x.jpg",
            "{0}_library_600x900.jpg",
            "{0}_header.jpg"
        };

        private static readonly string[] BackgroundCandidateTemplates =
        {
            "library_hero_2x.jpg",
            "library_hero.jpg",
            "{0}_library_hero.jpg"
        };

        private static readonly string[] FlatBackgroundCandidateTemplates =
        {
            "{0}_library_hero_2x.jpg",
            "{0}_library_hero.jpg"
        };

        private readonly IWindowsRegistry? registry;

        public SteamScanner(IWindowsRegistry? registry = null)
        {
            this.registry = registry;
        }

        /// <summary>扫描本地 Steam 已安装游戏；未传入 steamRoot 时尝试从注册表读取 SteamPath。</summary>
        public IReadOnlyList<GameItem> ScanInstalled(string? steamRoot = null)
        {
            string? resolvedRoot = ResolveSteamRoot(steamRoot);
            if (string.IsNullOrWhiteSpace(resolvedRoot) || !Directory.Exists(resolvedRoot))
                return Array.Empty<GameItem>();

            string libraryCacheDir = Path.Combine(resolvedRoot, "appcache", "librarycache");
            var libraryRoots = CollectLibraryRoots(resolvedRoot);
            var seenAppIds = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var results = new List<GameItem>();

            foreach (string libraryRoot in libraryRoots)
            {
                string steamAppsDir = Path.Combine(libraryRoot, "steamapps");
                if (!Directory.Exists(steamAppsDir))
                    continue;

                IEnumerable<string> manifestFiles;
                try
                {
                    manifestFiles = Directory.EnumerateFiles(steamAppsDir, "appmanifest_*.acf", SearchOption.TopDirectoryOnly)
                        .OrderBy(p => p, StringComparer.OrdinalIgnoreCase);
                }
                catch (IOException)
                {
                    continue;
                }
                catch (UnauthorizedAccessException)
                {
                    continue;
                }

                foreach (string manifestPath in manifestFiles)
                {
                    var item = TryParseManifest(manifestPath, steamAppsDir, libraryCacheDir);
                    if (item == null)
                        continue;

                    if (seenAppIds.Add(item.ItemId))
                        results.Add(item);
                }
            }

            return results;
        }

        /// <summary>对可能包含 Steam API Key 的诊断文本进行脱敏处理。</summary>
        public static string RedactSensitiveText(string? text, string? apiKey = null)
        {
            if (string.IsNullOrEmpty(text))
                return string.Empty;

            string sanitized = QueryKeyPattern.Replace(text, "$1***");
            if (!string.IsNullOrWhiteSpace(apiKey))
            {
                string trimmedKey = apiKey.Trim();
                sanitized = sanitized.Replace(trimmedKey, "***", StringComparison.Ordinal);
                string escapedKey = Uri.EscapeDataString(trimmedKey);
                if (!string.Equals(escapedKey, trimmedKey, StringComparison.Ordinal))
                    sanitized = sanitized.Replace(escapedKey, "***", StringComparison.Ordinal);
            }

            return sanitized;
        }

        /// <summary>调用 Steam Web API GetOwnedGames 获取账号已购游戏列表与游玩统计。</summary>
        public async Task<IReadOnlyList<RemoteSteamGame>> FetchOwnedAsync(
            string apiKey,
            string steamId64,
            HttpMessageHandler? handler = null,
            CancellationToken token = default)
        {
            if (string.IsNullOrWhiteSpace(apiKey))
                throw new ArgumentException("Steam Web API Key 不能为空。", nameof(apiKey));
            if (string.IsNullOrWhiteSpace(steamId64))
                throw new ArgumentException("SteamID64 不能为空。", nameof(steamId64));

            string url = "https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/"
                + "?key=" + Uri.EscapeDataString(apiKey.Trim())
                + "&steamid=" + Uri.EscapeDataString(steamId64.Trim())
                + "&include_appinfo=1&include_played_free_games=1";

            HttpClient client = handler != null ? new HttpClient(handler, disposeHandler: false) : SharedHttpClient;
            try
            {
                using var response = await client.GetAsync(url, token).ConfigureAwait(false);
                if (!response.IsSuccessStatusCode)
                {
                    throw new HttpRequestException(
                        $"Steam Web API 请求失败（HTTP {(int)response.StatusCode} {response.ReasonPhrase ?? response.StatusCode.ToString()}）。",
                        null,
                        response.StatusCode);
                }
                string payload = await response.Content.ReadAsStringAsync(token).ConfigureAwait(false);
                return ParseOwnedGamesPayload(payload);
            }
            catch (OperationCanceledException) when (token.IsCancellationRequested)
            {
                throw;
            }
            catch (HttpRequestException ex) when (ex.StatusCode.HasValue)
            {
                throw new HttpRequestException(
                    RedactSensitiveText(ex.Message, apiKey),
                    null,
                    ex.StatusCode);
            }
            catch (Exception ex)
            {
                throw new HttpRequestException(
                    $"Steam Web API 请求失败（{ex.GetType().Name}）：{RedactSensitiveText(ex.Message, apiKey)}");
            }
            finally
            {
                if (handler != null)
                    client.Dispose();
            }
        }

        /// <summary>将本地已安装 Steam 游戏与远端已购列表合并，补充未安装条目并同步更高游玩时长与最近游玩时间。</summary>
        public static IReadOnlyList<GameItem> MergeOwnedGames(
            IReadOnlyList<GameItem> installed,
            IReadOnlyList<RemoteSteamGame> owned,
            string? steamRoot = null)
        {
            var merged = new List<GameItem>();
            var byAppId = new Dictionary<string, GameItem>(StringComparer.OrdinalIgnoreCase);

            if (installed != null)
            {
                foreach (var item in installed)
                {
                    if (item == null || string.IsNullOrWhiteSpace(item.ItemId))
                        continue;

                    var copy = CloneGameItem(item);
                    if (!byAppId.ContainsKey(copy.ItemId))
                    {
                        byAppId[copy.ItemId] = copy;
                        merged.Add(copy);
                    }
                }
            }

            if (owned == null || owned.Count == 0)
                return merged;

            string? libraryCacheDir = string.IsNullOrWhiteSpace(steamRoot)
                ? null
                : Path.Combine(steamRoot, "appcache", "librarycache");

            foreach (var remote in owned)
            {
                if (remote == null || !IsValidGameAppId(remote.AppId))
                    continue;
                if (IsExcludedTool(remote.AppId, remote.Name))
                    continue;

                if (byAppId.TryGetValue(remote.AppId, out var existing))
                {
                    if (remote.PlaytimeSeconds > existing.Playtime)
                        existing.Playtime = remote.PlaytimeSeconds;
                    if (remote.LastPlayedUtc.HasValue &&
                        (!existing.LastActivity.HasValue || remote.LastPlayedUtc.Value > existing.LastActivity.Value))
                    {
                        existing.LastActivity = remote.LastPlayedUtc;
                    }
                    if (string.IsNullOrWhiteSpace(existing.Title) && !string.IsNullOrWhiteSpace(remote.Name))
                        existing.Title = remote.Name.Trim();
                    continue;
                }

                if (string.IsNullOrWhiteSpace(remote.Name))
                    continue;

                string? cover = libraryCacheDir != null ? FindLibraryCacheAsset(libraryCacheDir, remote.AppId, CoverCandidateTemplates, FlatCoverCandidateTemplates) : null;
                string? background = libraryCacheDir != null ? FindLibraryCacheAsset(libraryCacheDir, remote.AppId, BackgroundCandidateTemplates, FlatBackgroundCandidateTemplates) : null;

                var uninstalled = new GameItem
                {
                    Provider = "steam",
                    SourceInstance = "local",
                    ItemId = remote.AppId,
                    SourceId = remote.AppId,
                    Title = remote.Name.Trim(),
                    Platform = "Steam",
                    IsInstalled = false,
                    CanStart = false,
                    CanInstall = true,
                    Playtime = remote.PlaytimeSeconds,
                    LastActivity = remote.LastPlayedUtc,
                    CoverPath = cover,
                    BackgroundPath = background
                };

                byAppId[remote.AppId] = uninstalled;
                merged.Add(uninstalled);
            }

            return merged;
        }

        private string? ResolveSteamRoot(string? steamRoot)
        {
            if (!string.IsNullOrWhiteSpace(steamRoot))
                return NormalizePath(steamRoot);

            string? fromRegistry = registry?.GetCurrentUserString(SteamRegistrySubKey, SteamPathValueName);
            return string.IsNullOrWhiteSpace(fromRegistry) ? null : NormalizePath(fromRegistry);
        }

        private static List<string> CollectLibraryRoots(string steamRoot)
        {
            var roots = new List<string>();
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

            void TryAdd(string? rawPath)
            {
                if (string.IsNullOrWhiteSpace(rawPath))
                    return;
                string normalized = NormalizePath(rawPath);
                if (seen.Add(normalized))
                    roots.Add(normalized);
            }

            TryAdd(steamRoot);

            string libraryFoldersPath = Path.Combine(steamRoot, "steamapps", "libraryfolders.vdf");
            if (!File.Exists(libraryFoldersPath))
                return roots;

            string content;
            try
            {
                content = File.ReadAllText(libraryFoldersPath, Encoding.UTF8);
            }
            catch (IOException)
            {
                return roots;
            }
            catch (UnauthorizedAccessException)
            {
                return roots;
            }

            var root = VdfParser.ParseLenient(content, out _);
            var librariesNode = root.GetChild("libraryfolders");
            if (librariesNode == null || !librariesNode.IsObject)
                return roots;

            foreach (var entry in librariesNode.Children)
            {
                if (entry.IsObject)
                {
                    // 新版 libraryfolders.vdf: "0" { "path" "D:\\SteamLibrary" ... }
                    TryAdd(entry.GetString("path"));
                }
                else if (int.TryParse(entry.Key, NumberStyles.Integer, CultureInfo.InvariantCulture, out _))
                {
                    // 旧版 libraryfolders.vdf: "1" "D:\\SteamLibrary"
                    TryAdd(entry.Value);
                }
            }

            return roots;
        }

        private static GameItem? TryParseManifest(string manifestPath, string steamAppsDir, string libraryCacheDir)
        {
            string content;
            try
            {
                content = File.ReadAllText(manifestPath, Encoding.UTF8);
            }
            catch (IOException)
            {
                return null;
            }
            catch (UnauthorizedAccessException)
            {
                return null;
            }

            if (!VdfParser.TryParse(content, out var doc, out _) || doc == null)
                return null;

            var appState = doc.GetChild("AppState");
            if (appState == null || !appState.IsObject)
                return null;

            string? appId = appState.GetString("appid");
            string? name = appState.GetString("name")?.Trim();
            string? stateFlagsRaw = appState.GetString("StateFlags")?.Trim();
            string? installDirName = appState.GetString("installdir")?.Trim();
            string? lastPlayedRaw = appState.GetString("LastPlayed")?.Trim();

            if (!IsValidGameAppId(appId) || string.IsNullOrWhiteSpace(name))
                return null;

            if (IsExcludedTool(appId!, name))
                return null;

            if (!int.TryParse(stateFlagsRaw, NumberStyles.Integer, CultureInfo.InvariantCulture, out int stateFlags)
                || (stateFlags & StateFullyInstalledFlag) == 0)
            {
                return null;
            }

            string? installDirectory = ResolveInstallDirectory(steamAppsDir, installDirName);

            DateTime? lastActivity = null;
            if (long.TryParse(lastPlayedRaw, NumberStyles.Integer, CultureInfo.InvariantCulture, out long lastPlayedUnix)
                && lastPlayedUnix > 0)
            {
                lastActivity = DateTimeOffset.FromUnixTimeSeconds(lastPlayedUnix).UtcDateTime;
            }

            string? coverPath = FindLibraryCacheAsset(libraryCacheDir, appId!, CoverCandidateTemplates, FlatCoverCandidateTemplates);
            string? backgroundPath = FindLibraryCacheAsset(libraryCacheDir, appId!, BackgroundCandidateTemplates, FlatBackgroundCandidateTemplates);

            return new GameItem
            {
                Provider = "steam",
                SourceInstance = "local",
                ItemId = appId!,
                SourceId = appId!,
                Title = name,
                Platform = "Steam",
                IsInstalled = true,
                CanStart = true,
                CanInstall = false,
                InstallDirectory = installDirectory,
                CoverPath = coverPath,
                BackgroundPath = backgroundPath,
                LastActivity = lastActivity
            };
        }

        private static string? FindLibraryCacheAsset(
            string libraryCacheDir,
            string appId,
            string[] subdirTemplates,
            string[] flatTemplates)
        {
            if (string.IsNullOrWhiteSpace(libraryCacheDir) || !Directory.Exists(libraryCacheDir))
                return null;

            string appDir = Path.Combine(libraryCacheDir, appId);
            if (Directory.Exists(appDir))
            {
                foreach (string template in subdirTemplates)
                {
                    string candidate = Path.Combine(appDir, string.Format(CultureInfo.InvariantCulture, template, appId));
                    if (File.Exists(candidate))
                        return candidate;
                }

                // 兼容新版 Steam 在 <appid>/<hash>/ 下存放封面的目录布局
                try
                {
                    foreach (string hashDir in Directory.EnumerateDirectories(appDir).OrderBy(d => d, StringComparer.OrdinalIgnoreCase))
                    {
                        foreach (string template in subdirTemplates)
                        {
                            string candidate = Path.Combine(hashDir, string.Format(CultureInfo.InvariantCulture, template, appId));
                            if (File.Exists(candidate))
                                return candidate;
                        }
                    }
                }
                catch (IOException) { }
                catch (UnauthorizedAccessException) { }
            }

            foreach (string template in flatTemplates)
            {
                string candidate = Path.Combine(libraryCacheDir, string.Format(CultureInfo.InvariantCulture, template, appId));
                if (File.Exists(candidate))
                    return candidate;
            }

            return null;
        }

        private static IReadOnlyList<RemoteSteamGame> ParseOwnedGamesPayload(string json)
        {
            var results = new List<RemoteSteamGame>();
            if (string.IsNullOrWhiteSpace(json))
                return results;

            using var doc = JsonDocument.Parse(json);
            if (doc.RootElement.ValueKind != JsonValueKind.Object)
                return results;

            if (!TryGetPropertyCaseInsensitive(doc.RootElement, "response", out var responseEl)
                || responseEl.ValueKind != JsonValueKind.Object)
            {
                return results;
            }

            if (!TryGetPropertyCaseInsensitive(responseEl, "games", out var gamesEl)
                || gamesEl.ValueKind != JsonValueKind.Array)
            {
                return results;
            }

            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var gameEl in gamesEl.EnumerateArray())
            {
                if (gameEl.ValueKind != JsonValueKind.Object)
                    continue;

                string? appId = TryReadAppId(gameEl);
                if (!IsValidGameAppId(appId) || !seen.Add(appId!))
                    continue;

                string name = TryGetPropertyCaseInsensitive(gameEl, "name", out var nameEl) && nameEl.ValueKind == JsonValueKind.String
                    ? (nameEl.GetString() ?? string.Empty).Trim()
                    : string.Empty;

                if (IsExcludedTool(appId!, name))
                    continue;

                ulong playtimeSeconds = 0;
                if (TryGetPropertyCaseInsensitive(gameEl, "playtime_forever", out var playtimeEl)
                    && playtimeEl.ValueKind == JsonValueKind.Number
                    && playtimeEl.TryGetInt64(out long playtimeMinutes)
                    && playtimeMinutes > 0)
                {
                    playtimeSeconds = (ulong)playtimeMinutes * 60UL;
                }

                DateTime? lastPlayedUtc = null;
                if (TryGetPropertyCaseInsensitive(gameEl, "rtime_last_played", out var lastPlayedEl)
                    && lastPlayedEl.ValueKind == JsonValueKind.Number
                    && lastPlayedEl.TryGetInt64(out long lastPlayedUnix)
                    && lastPlayedUnix > 0)
                {
                    lastPlayedUtc = DateTimeOffset.FromUnixTimeSeconds(lastPlayedUnix).UtcDateTime;
                }

                results.Add(new RemoteSteamGame
                {
                    AppId = appId!,
                    Name = name,
                    PlaytimeSeconds = playtimeSeconds,
                    LastPlayedUtc = lastPlayedUtc
                });
            }

            return results;
        }

        private static string? TryReadAppId(JsonElement obj)
        {
            if (!TryGetPropertyCaseInsensitive(obj, "appid", out var appIdEl))
                return null;
            if (appIdEl.ValueKind == JsonValueKind.Number && appIdEl.TryGetInt64(out long numericId) && numericId > 0)
                return numericId.ToString(CultureInfo.InvariantCulture);
            if (appIdEl.ValueKind == JsonValueKind.String)
                return appIdEl.GetString();
            return null;
        }

        private static bool TryGetPropertyCaseInsensitive(JsonElement obj, string name, out JsonElement value)
        {
            if (obj.TryGetProperty(name, out value))
                return true;
            foreach (var prop in obj.EnumerateObject())
            {
                if (string.Equals(prop.Name, name, StringComparison.OrdinalIgnoreCase))
                {
                    value = prop.Value;
                    return true;
                }
            }
            value = default;
            return false;
        }

        private static bool IsValidGameAppId(string? appId)
        {
            return !string.IsNullOrEmpty(appId)
                && long.TryParse(appId, NumberStyles.None, CultureInfo.InvariantCulture, out long id)
                && id > 0;
        }

        private static string? ResolveInstallDirectory(string steamAppsDir, string? installDirName)
        {
            if (string.IsNullOrWhiteSpace(installDirName))
                return null;

            string normalized = installDirName
                .Replace('\\', Path.DirectorySeparatorChar)
                .Replace('/', Path.DirectorySeparatorChar);
            if (Path.IsPathRooted(normalized) || (normalized.Length >= 2 && normalized[1] == ':'))
                return null;

            try
            {
                string commonDir = Path.GetFullPath(Path.Combine(steamAppsDir, "common"))
                    .TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
                string commonPrefix = commonDir + Path.DirectorySeparatorChar;
                string candidate = Path.GetFullPath(Path.Combine(commonDir, normalized));
                return candidate.StartsWith(commonPrefix, StringComparison.OrdinalIgnoreCase)
                    ? candidate
                    : null;
            }
            catch (Exception)
            {
                return null;
            }
        }

        private static bool IsExcludedTool(string appId, string? name)
        {
            if (ExcludedToolAppIds.Contains(appId))
                return true;
            if (string.IsNullOrWhiteSpace(name))
                return false;
            return string.Equals(name, "Steamworks Common Redistributables", StringComparison.OrdinalIgnoreCase)
                || name.StartsWith("Steam Linux Runtime", StringComparison.OrdinalIgnoreCase)
                || name.StartsWith("Proton ", StringComparison.OrdinalIgnoreCase);
        }

        private static string NormalizePath(string path)
        {
            string trimmed = path.Trim();
            if (Path.DirectorySeparatorChar != '\\' && trimmed.Contains('\\'))
            {
                // 若在非 Windows 环境下保留盘符测试路径或转换相对分隔符，仅在非盘符路径上统一分隔符
                if (!(trimmed.Length >= 2 && trimmed[1] == ':'))
                    trimmed = trimmed.Replace('\\', Path.DirectorySeparatorChar);
            }
            return trimmed.TrimEnd('/', '\\');
        }

        private static GameItem CloneGameItem(GameItem source)
        {
            return new GameItem
            {
                Provider = source.Provider,
                SourceInstance = source.SourceInstance,
                ItemId = source.ItemId,
                Title = source.Title,
                CoverPath = source.CoverPath,
                BackgroundPath = source.BackgroundPath,
                IsInstalled = source.IsInstalled,
                LastActivity = source.LastActivity,
                Platform = source.Platform,
                Description = source.Description,
                SourceId = source.SourceId,
                InstallDirectory = source.InstallDirectory,
                Playtime = source.Playtime,
                Favorite = source.Favorite,
                CanStart = source.CanStart,
                CanInstall = source.CanInstall
            };
        }
    }
}
