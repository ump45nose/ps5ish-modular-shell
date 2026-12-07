using System;
using System.IO;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace ModularShell.Standalone
{
    /// <summary>独立宿主持久化设置（位于 &lt;UserDataRoot&gt;/standalone/settings.json）。</summary>
    public sealed class StandaloneSettings
    {
        public const int CurrentSchema = 1;
        private const long MaxFileBytes = 131072;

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

        public int Schema { get; set; } = CurrentSchema;
        public string SteamApiKey { get; set; } = string.Empty;
        public string SteamId64 { get; set; } = string.Empty;
        public bool ScanSteam { get; set; } = true;
        public bool ScanEpic { get; set; } = true;
        public bool ScanXbox { get; set; } = true;
        public bool StartFullscreen { get; set; } = true;
        public bool EnableSdlGamepad { get; set; } = true;
        public bool AutoSyncOwnedSteam { get; set; } = false;

        /// <summary>加载回退时的只读诊断消息，不写入 JSON。</summary>
        [JsonIgnore]
        public string Diagnostic { get; set; }

        public static string GetPath(string userDataRoot)
        {
            if (string.IsNullOrWhiteSpace(userDataRoot))
                throw new ArgumentException("用户数据目录不能为空。", nameof(userDataRoot));
            return Path.Combine(userDataRoot, "standalone", "settings.json");
        }

        /// <summary>读取设置；文件不存在返回默认值，损坏 JSON 或不支持的 schema 安全回退默认值并保留诊断信息。</summary>
        public static StandaloneSettings Load(string userDataRoot)
        {
            string path = GetPath(userDataRoot);
            if (!File.Exists(path))
                return new StandaloneSettings();

            try
            {
                var info = new FileInfo(path);
                if (info.Length > MaxFileBytes)
                    return Fallback("独立配置文件超过 128 KiB 限额，已回退默认设置。");

                string json = File.ReadAllText(path, Encoding.UTF8);
                using (var doc = JsonDocument.Parse(json, new JsonDocumentOptions { CommentHandling = JsonCommentHandling.Skip, AllowTrailingCommas = true }))
                {
                    if (doc.RootElement.ValueKind != JsonValueKind.Object)
                        return Fallback("独立配置文件根节点不是 JSON 对象，已回退默认设置。");

                    int? schema = TryReadSchema(doc.RootElement);
                    if (!schema.HasValue)
                        return Fallback("独立配置文件缺少 schema 版本字段，已回退默认设置。");
                    if (schema.Value != CurrentSchema)
                        return Fallback("独立配置文件 schema 版本不受支持（" + schema.Value + "），已回退默认设置。");
                }

                var loaded = JsonSerializer.Deserialize<StandaloneSettings>(json, ReadOptions);
                if (loaded == null)
                    return Fallback("独立配置文件解析为空，已回退默认设置。");

                loaded.Schema = CurrentSchema;
                loaded.SteamApiKey = loaded.SteamApiKey ?? string.Empty;
                loaded.SteamId64 = loaded.SteamId64 ?? string.Empty;
                loaded.Diagnostic = null;
                return loaded;
            }
            catch (Exception ex)
            {
                return Fallback("独立配置文件损坏或不可读，已回退默认设置：" + ex.Message);
            }
        }

        /// <summary>临时文件完整落盘并原子替换目标文件，覆盖旧文件时保留 .bak 备份。</summary>
        public void Save(string userDataRoot)
        {
            if (Schema != CurrentSchema)
                throw new InvalidDataException("不支持的独立配置 schema 版本：" + Schema);

            string path = GetPath(userDataRoot);
            string directory = Path.GetDirectoryName(path);
            Directory.CreateDirectory(directory);

            string temporary = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
            string backup = path + ".bak";
            try
            {
                string payload = JsonSerializer.Serialize(this, WriteOptions);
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
            finally
            {
                if (File.Exists(temporary))
                {
                    try { File.Delete(temporary); } catch { }
                }
            }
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

        private static StandaloneSettings Fallback(string diagnostic)
        {
            return new StandaloneSettings { Diagnostic = diagnostic };
        }
    }
}
