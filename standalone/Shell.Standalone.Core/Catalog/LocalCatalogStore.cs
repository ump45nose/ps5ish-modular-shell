using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json;

namespace ModularShell.Standalone
{
    /// <summary>用户手动添加的本地游戏条目。</summary>
    public sealed class ManualGameEntry
    {
        public string Id { get; set; } = string.Empty;
        public string Title { get; set; } = string.Empty;
        public string ExecutablePath { get; set; } = string.Empty;
        public string? Arguments { get; set; }
        public string? WorkingDirectory { get; set; }
        public string? CoverPath { get; set; }
        public string? BackgroundPath { get; set; }
        public string Platform { get; set; } = "PC";
    }

    /// <summary>按完整游戏键保存的本地覆盖元数据。</summary>
    public sealed class CatalogOverride
    {
        public bool Favorite { get; set; }
        public bool Hidden { get; set; }
        public ulong PlaytimeSeconds { get; set; }
        public DateTime? LastActivityUtc { get; set; }
    }

    /// <summary>独立版游戏库持久化数据模型（位于 &lt;UserDataRoot&gt;/standalone/catalog.json）。</summary>
    public sealed class CatalogData
    {
        public const int CurrentSchema = 1;

        public int Schema { get; set; } = CurrentSchema;
        public List<ManualGameEntry> ManualGames { get; set; } = new List<ManualGameEntry>();
        public Dictionary<string, CatalogOverride> Overrides { get; set; } = new Dictionary<string, CatalogOverride>(StringComparer.OrdinalIgnoreCase);
        public List<RemoteSteamGame> RemoteSteamGames { get; set; } = new List<RemoteSteamGame>();
    }

    /// <summary>线程安全的本地游戏库原子持久化存储，使用临时文件 + File.Replace 并保留 .bak 备份。</summary>
    public sealed class LocalCatalogStore
    {
        private const long MaxFileBytes = 16 * 1024 * 1024;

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

        private readonly object gate = new object();
        private readonly string filePath;
        private CatalogData data = new CatalogData();
        private bool loaded;
        private string? lastDiagnostic;

        public LocalCatalogStore(string userDataRoot)
        {
            filePath = GetPath(userDataRoot);
        }

        public string FilePath => filePath;

        /// <summary>最近一次加载发生回退时的诊断消息；加载正常时为 null。</summary>
        public string? LastDiagnostic
        {
            get { lock (gate) { return lastDiagnostic; } }
        }

        public static string GetPath(string userDataRoot)
        {
            if (string.IsNullOrWhiteSpace(userDataRoot))
                throw new ArgumentException("用户数据目录不能为空。", nameof(userDataRoot));
            return Path.Combine(userDataRoot, "standalone", "catalog.json");
        }

        /// <summary>构造统一的游戏完整身份键（provider:sourceInstance:itemId）。</summary>
        public static string BuildKey(string? provider, string? sourceInstance, string? itemId)
        {
            string p = (provider ?? string.Empty).Trim().ToLowerInvariant();
            string s = (sourceInstance ?? string.Empty).Trim().ToLowerInvariant();
            string i = (itemId ?? string.Empty).Trim();
            return $"{p}:{s}:{i}";
        }

        public static string BuildKey(GameItem item)
        {
            if (item == null)
                throw new ArgumentNullException(nameof(item));
            return BuildKey(item.Provider, item.SourceInstance, item.ItemId);
        }

        /// <summary>从磁盘读取目录数据；文件不存在返回默认空数据，损坏或版本不兼容时安全回退并记录 LastDiagnostic。</summary>
        public CatalogData Load()
        {
            lock (gate)
            {
                LoadFromDiskLocked();
                return CloneData(data);
            }
        }

        /// <summary>返回当前内存状态深拷贝（尚未加载时自动触发一次磁盘加载）。</summary>
        public CatalogData GetSnapshot()
        {
            lock (gate)
            {
                EnsureLoadedLocked();
                return CloneData(data);
            }
        }

        /// <summary>将当前数据以临时文件 + File.Replace 原子落盘并保留 .bak 备份。</summary>
        public void Save()
        {
            lock (gate)
            {
                EnsureLoadedLocked();
                SaveLocked();
            }
        }

        public void SetFavorite(string key, bool favorite)
        {
            ValidateKey(key);
            lock (gate)
            {
                EnsureLoadedLocked();
                var entry = GetOrCreateOverrideLocked(key);
                entry.Favorite = favorite;
                SaveLocked();
            }
        }

        public void SetHidden(string key, bool hidden)
        {
            ValidateKey(key);
            lock (gate)
            {
                EnsureLoadedLocked();
                var entry = GetOrCreateOverrideLocked(key);
                entry.Hidden = hidden;
                SaveLocked();
            }
        }

        public void RecordSession(string key, ulong addedSeconds, DateTime endedUtc)
        {
            ValidateKey(key);
            DateTime normalizedUtc = endedUtc.Kind == DateTimeKind.Unspecified
                ? DateTime.SpecifyKind(endedUtc, DateTimeKind.Utc)
                : endedUtc.ToUniversalTime();

            lock (gate)
            {
                EnsureLoadedLocked();
                var entry = GetOrCreateOverrideLocked(key);
                entry.PlaytimeSeconds = ulong.MaxValue - entry.PlaytimeSeconds < addedSeconds
                    ? ulong.MaxValue
                    : entry.PlaytimeSeconds + addedSeconds;

                if (!entry.LastActivityUtc.HasValue || normalizedUtc > entry.LastActivityUtc.Value)
                    entry.LastActivityUtc = normalizedUtc;

                SaveLocked();
            }
        }

        public ManualGameEntry AddManualGame(ManualGameEntry entry)
        {
            if (entry == null)
                throw new ArgumentNullException(nameof(entry));
            if (string.IsNullOrWhiteSpace(entry.Title))
                throw new ArgumentException("手动游戏标题不能为空。", nameof(entry));
            if (string.IsNullOrWhiteSpace(entry.ExecutablePath))
                throw new ArgumentException("手动游戏可执行文件路径不能为空。", nameof(entry));

            string id = string.IsNullOrWhiteSpace(entry.Id) ? Guid.NewGuid().ToString("N") : entry.Id.Trim();
            var normalized = new ManualGameEntry
            {
                Id = id,
                Title = entry.Title.Trim(),
                ExecutablePath = entry.ExecutablePath.Trim(),
                Arguments = string.IsNullOrWhiteSpace(entry.Arguments) ? null : entry.Arguments,
                WorkingDirectory = string.IsNullOrWhiteSpace(entry.WorkingDirectory) ? null : entry.WorkingDirectory.Trim(),
                CoverPath = string.IsNullOrWhiteSpace(entry.CoverPath) ? null : entry.CoverPath.Trim(),
                BackgroundPath = string.IsNullOrWhiteSpace(entry.BackgroundPath) ? null : entry.BackgroundPath.Trim(),
                Platform = string.IsNullOrWhiteSpace(entry.Platform) ? "PC" : entry.Platform.Trim()
            };

            lock (gate)
            {
                EnsureLoadedLocked();
                int existingIndex = data.ManualGames.FindIndex(g =>
                    string.Equals(g.Id, normalized.Id, StringComparison.OrdinalIgnoreCase));

                if (existingIndex >= 0)
                    data.ManualGames[existingIndex] = normalized;
                else
                    data.ManualGames.Add(normalized);

                SaveLocked();
                return CloneManualGame(normalized);
            }
        }

        public bool RemoveManualGame(string id)
        {
            if (string.IsNullOrWhiteSpace(id))
                return false;

            string trimmedId = id.Trim();
            lock (gate)
            {
                EnsureLoadedLocked();
                int removed = data.ManualGames.RemoveAll(g =>
                    string.Equals(g.Id, trimmedId, StringComparison.OrdinalIgnoreCase));
                if (removed <= 0)
                    return false;

                SaveLocked();
                return true;
            }
        }

        public void UpdateRemoteSteamCache(IReadOnlyList<RemoteSteamGame>? games)
        {
            var sanitized = new List<RemoteSteamGame>();
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

            if (games != null)
            {
                foreach (var game in games)
                {
                    if (game == null || string.IsNullOrWhiteSpace(game.AppId))
                        continue;

                    string appId = game.AppId.Trim();
                    if (!seen.Add(appId))
                        continue;

                    sanitized.Add(new RemoteSteamGame
                    {
                        AppId = appId,
                        Name = (game.Name ?? string.Empty).Trim(),
                        PlaytimeSeconds = game.PlaytimeSeconds,
                        LastPlayedUtc = game.LastPlayedUtc
                    });
                }
            }

            lock (gate)
            {
                EnsureLoadedLocked();
                data.RemoteSteamGames = sanitized;
                SaveLocked();
            }
        }

        private void EnsureLoadedLocked()
        {
            if (!loaded)
                LoadFromDiskLocked();
        }

        private void LoadFromDiskLocked()
        {
            loaded = true;
            if (!File.Exists(filePath))
            {
                data = new CatalogData();
                lastDiagnostic = null;
                return;
            }

            try
            {
                var info = new FileInfo(filePath);
                if (info.Length > MaxFileBytes)
                {
                    FallbackLocked("本地游戏库文件超过 16 MiB 限额，已回退为空目录。");
                    return;
                }

                string json = File.ReadAllText(filePath, Encoding.UTF8);
                using (var doc = JsonDocument.Parse(json, new JsonDocumentOptions { CommentHandling = JsonCommentHandling.Skip, AllowTrailingCommas = true }))
                {
                    if (doc.RootElement.ValueKind != JsonValueKind.Object)
                    {
                        FallbackLocked("本地游戏库文件根节点不是 JSON 对象，已回退为空目录。");
                        return;
                    }

                    int? schema = TryReadSchema(doc.RootElement);
                    if (!schema.HasValue)
                    {
                        FallbackLocked("本地游戏库文件缺少 schema 版本字段，已回退为空目录。");
                        return;
                    }

                    if (schema.Value != CatalogData.CurrentSchema)
                    {
                        FallbackLocked($"本地游戏库文件 schema 版本不受支持（{schema.Value}），已回退为空目录。");
                        return;
                    }
                }

                var parsed = JsonSerializer.Deserialize<CatalogData>(json, ReadOptions);
                if (parsed == null)
                {
                    FallbackLocked("本地游戏库文件解析结果为空，已回退为空目录。");
                    return;
                }

                data = NormalizeLoadedData(parsed);
                lastDiagnostic = null;
            }
            catch (Exception ex)
            {
                FallbackLocked("本地游戏库文件损坏或不可读，已回退为空目录：" + ex.Message);
            }
        }

        private void FallbackLocked(string diagnostic)
        {
            data = new CatalogData();
            lastDiagnostic = diagnostic;
        }

        private void SaveLocked()
        {
            if (data.Schema != CatalogData.CurrentSchema)
                throw new InvalidDataException("不支持的本地游戏库 schema 版本：" + data.Schema);

            string? directory = Path.GetDirectoryName(filePath);
            if (!string.IsNullOrWhiteSpace(directory))
                Directory.CreateDirectory(directory);

            string temporary = filePath + "." + Guid.NewGuid().ToString("N") + ".tmp";
            string backup = filePath + ".bak";

            try
            {
                string payload = JsonSerializer.Serialize(data, WriteOptions);
                using (var stream = new FileStream(temporary, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                using (var writer = new StreamWriter(stream, new UTF8Encoding(false)))
                {
                    writer.Write(payload);
                    writer.Flush();
                    stream.Flush(true);
                }

                if (File.Exists(filePath))
                    File.Replace(temporary, filePath, backup, ignoreMetadataErrors: true);
                else
                    File.Move(temporary, filePath);
            }
            finally
            {
                if (File.Exists(temporary))
                {
                    try { File.Delete(temporary); } catch { }
                }
            }
        }

        private CatalogOverride GetOrCreateOverrideLocked(string key)
        {
            string normalizedKey = key.Trim();
            if (!data.Overrides.TryGetValue(normalizedKey, out var entry) || entry == null)
            {
                entry = new CatalogOverride();
                data.Overrides[normalizedKey] = entry;
            }
            return entry;
        }

        private static void ValidateKey(string key)
        {
            if (string.IsNullOrWhiteSpace(key))
                throw new ArgumentException("游戏完整键不能为空。", nameof(key));
        }

        private static int? TryReadSchema(JsonElement root)
        {
            foreach (var property in root.EnumerateObject())
            {
                if (string.Equals(property.Name, "schema", StringComparison.OrdinalIgnoreCase))
                {
                    if (property.Value.ValueKind == JsonValueKind.Number && property.Value.TryGetInt32(out int value))
                        return value;
                    return -1;
                }
            }
            return null;
        }

        private static CatalogData NormalizeLoadedData(CatalogData raw)
        {
            var normalized = new CatalogData { Schema = CatalogData.CurrentSchema };

            if (raw.ManualGames != null)
            {
                var seenIds = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
                foreach (var game in raw.ManualGames)
                {
                    if (game == null || string.IsNullOrWhiteSpace(game.Id) || string.IsNullOrWhiteSpace(game.Title))
                        continue;
                    if (seenIds.Add(game.Id))
                        normalized.ManualGames.Add(CloneManualGame(game));
                }
            }

            if (raw.Overrides != null)
            {
                foreach (var kvp in raw.Overrides)
                {
                    if (string.IsNullOrWhiteSpace(kvp.Key) || kvp.Value == null)
                        continue;
                    normalized.Overrides[kvp.Key.Trim()] = CloneOverride(kvp.Value);
                }
            }

            if (raw.RemoteSteamGames != null)
            {
                var seenAppIds = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
                foreach (var remote in raw.RemoteSteamGames)
                {
                    if (remote == null || string.IsNullOrWhiteSpace(remote.AppId))
                        continue;
                    if (seenAppIds.Add(remote.AppId))
                        normalized.RemoteSteamGames.Add(CloneRemoteSteamGame(remote));
                }
            }

            return normalized;
        }

        private static CatalogData CloneData(CatalogData source)
        {
            var copy = new CatalogData { Schema = source.Schema };
            foreach (var game in source.ManualGames)
                copy.ManualGames.Add(CloneManualGame(game));
            foreach (var kvp in source.Overrides)
                copy.Overrides[kvp.Key] = CloneOverride(kvp.Value);
            foreach (var remote in source.RemoteSteamGames)
                copy.RemoteSteamGames.Add(CloneRemoteSteamGame(remote));
            return copy;
        }

        private static ManualGameEntry CloneManualGame(ManualGameEntry source)
        {
            return new ManualGameEntry
            {
                Id = source.Id,
                Title = source.Title,
                ExecutablePath = source.ExecutablePath,
                Arguments = source.Arguments,
                WorkingDirectory = source.WorkingDirectory,
                CoverPath = source.CoverPath,
                BackgroundPath = source.BackgroundPath,
                Platform = string.IsNullOrWhiteSpace(source.Platform) ? "PC" : source.Platform
            };
        }

        private static CatalogOverride CloneOverride(CatalogOverride source)
        {
            return new CatalogOverride
            {
                Favorite = source.Favorite,
                Hidden = source.Hidden,
                PlaytimeSeconds = source.PlaytimeSeconds,
                LastActivityUtc = source.LastActivityUtc
            };
        }

        private static RemoteSteamGame CloneRemoteSteamGame(RemoteSteamGame source)
        {
            return new RemoteSteamGame
            {
                AppId = source.AppId,
                Name = source.Name,
                PlaytimeSeconds = source.PlaytimeSeconds,
                LastPlayedUtc = source.LastPlayedUtc
            };
        }
    }
}
