using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json;

namespace ModularShell.Standalone
{
    /// <summary>Epic 本地清单扫描出的完整条目（包含展示模型、启动 URI 与主程序名）。</summary>
    public sealed class EpicGameEntry
    {
        public EpicGameEntry(GameItem item, string launchExecutable, string launchUri)
        {
            Item = item ?? throw new ArgumentNullException(nameof(item));
            LaunchExecutable = launchExecutable ?? string.Empty;
            LaunchUri = launchUri ?? string.Empty;
        }

        public GameItem Item { get; }
        public string LaunchExecutable { get; }
        public string LaunchUri { get; }
    }

    /// <summary>Epic Games 免登录本地 *.item 清单扫描器。</summary>
    public sealed class EpicScanner
    {
        private static readonly JsonDocumentOptions ReadOptions = new JsonDocumentOptions
        {
            CommentHandling = JsonCommentHandling.Skip,
            AllowTrailingCommas = true
        };

        /// <summary>扫描 Epic Manifests 目录并返回已安装主游戏列表。</summary>
        public IReadOnlyList<GameItem> ScanInstalled(string manifestsDirectory)
        {
            var entries = ScanEntries(manifestsDirectory);
            if (entries.Count == 0)
                return Array.Empty<GameItem>();

            var items = new List<GameItem>(entries.Count);
            foreach (var entry in entries)
                items.Add(entry.Item);
            return items;
        }

        /// <summary>扫描 Epic Manifests 目录并返回含启动 URI 与主程序信息的完整条目。</summary>
        public IReadOnlyList<EpicGameEntry> ScanEntries(string manifestsDirectory)
        {
            if (string.IsNullOrWhiteSpace(manifestsDirectory) || !Directory.Exists(manifestsDirectory))
                return Array.Empty<EpicGameEntry>();

            IEnumerable<string> manifestFiles;
            try
            {
                manifestFiles = Directory.EnumerateFiles(manifestsDirectory, "*.item", SearchOption.TopDirectoryOnly)
                    .OrderBy(p => p, StringComparer.OrdinalIgnoreCase);
            }
            catch (IOException)
            {
                return Array.Empty<EpicGameEntry>();
            }
            catch (UnauthorizedAccessException)
            {
                return Array.Empty<EpicGameEntry>();
            }

            var seenAppNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var results = new List<EpicGameEntry>();

            foreach (string file in manifestFiles)
            {
                var entry = TryParseManifest(file);
                if (entry == null)
                    continue;

                if (seenAppNames.Add(entry.Item.ItemId))
                    results.Add(entry);
            }

            return results;
        }

        /// <summary>构造 Epic Games Launcher 协议启动 URI。</summary>
        public static string BuildLaunchUri(string appName, string? catalogNamespace = null, string? catalogItemId = null)
        {
            if (string.IsNullOrWhiteSpace(appName))
                throw new ArgumentException("Epic AppName 不能为空。", nameof(appName));

            string trimmedApp = appName.Trim();
            string target = !string.IsNullOrWhiteSpace(catalogNamespace) && !string.IsNullOrWhiteSpace(catalogItemId)
                ? Uri.EscapeDataString($"{catalogNamespace.Trim()}:{catalogItemId.Trim()}:{trimmedApp}")
                : Uri.EscapeDataString(trimmedApp);

            return $"com.epicgames.launcher://apps/{target}?action=launch&silent=true";
        }

        private static EpicGameEntry? TryParseManifest(string filePath)
        {
            string json;
            try
            {
                json = File.ReadAllText(filePath, Encoding.UTF8);
            }
            catch (IOException)
            {
                return null;
            }
            catch (UnauthorizedAccessException)
            {
                return null;
            }

            try
            {
                using var doc = JsonDocument.Parse(json, ReadOptions);
                if (doc.RootElement.ValueKind != JsonValueKind.Object)
                    return null;

                var root = doc.RootElement;

                if (TryGetBool(root, "bIsIncompleteInstall", out bool isIncomplete) && isIncomplete)
                    return null;

                if (TryGetBool(root, "bIsApplication", out bool isApplication) && !isApplication)
                    return null;

                string? displayName = TryGetString(root, "DisplayName")?.Trim();
                string? appName = TryGetString(root, "AppName")?.Trim();
                string? installLocation = TryGetString(root, "InstallLocation")?.Trim();
                string? launchExecutable = TryGetString(root, "LaunchExecutable")?.Trim();
                string? mainGameAppName = TryGetString(root, "MainGameAppName")?.Trim();

                if (string.IsNullOrWhiteSpace(displayName)
                    || string.IsNullOrWhiteSpace(appName)
                    || string.IsNullOrWhiteSpace(installLocation)
                    || string.IsNullOrWhiteSpace(launchExecutable))
                {
                    return null;
                }

                // 过滤 DLC / 附加组件（MainGameAppName 与 AppName 不一致）
                if (!string.IsNullOrWhiteSpace(mainGameAppName)
                    && !string.Equals(mainGameAppName, appName, StringComparison.OrdinalIgnoreCase))
                {
                    return null;
                }

                // 过滤虚幻引擎与插件等非游戏条目
                if (IsNonGameCategory(root, appName))
                    return null;

                string? catalogNamespace = TryGetString(root, "CatalogNamespace")?.Trim();
                string? catalogItemId = TryGetString(root, "CatalogItemId")?.Trim();
                string launchUri = BuildLaunchUri(appName, catalogNamespace, catalogItemId);

                var item = new GameItem
                {
                    Provider = "epic",
                    SourceInstance = "local",
                    ItemId = appName,
                    SourceId = appName,
                    Title = displayName,
                    Platform = "Epic",
                    IsInstalled = true,
                    CanStart = true,
                    CanInstall = false,
                    InstallDirectory = installLocation
                };

                return new EpicGameEntry(item, launchExecutable, launchUri);
            }
            catch (JsonException)
            {
                return null;
            }
        }

        private static bool IsNonGameCategory(JsonElement root, string appName)
        {
            if (appName.StartsWith("UE_", StringComparison.OrdinalIgnoreCase))
                return true;

            if (!TryGetProperty(root, "AppCategories", out var categories) || categories.ValueKind != JsonValueKind.Array)
                return false;

            bool hasGameCategory = false;
            bool hasEngineOrPlugin = false;
            foreach (var element in categories.EnumerateArray())
            {
                if (element.ValueKind != JsonValueKind.String)
                    continue;
                string value = element.GetString() ?? string.Empty;
                if (string.Equals(value, "games", StringComparison.OrdinalIgnoreCase))
                    hasGameCategory = true;
                else if (string.Equals(value, "engines", StringComparison.OrdinalIgnoreCase)
                    || string.Equals(value, "plugins", StringComparison.OrdinalIgnoreCase))
                    hasEngineOrPlugin = true;
            }

            return hasEngineOrPlugin && !hasGameCategory;
        }

        private static bool TryGetProperty(JsonElement obj, string name, out JsonElement value)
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

        private static string? TryGetString(JsonElement obj, string name)
        {
            return TryGetProperty(obj, name, out var el) && el.ValueKind == JsonValueKind.String
                ? el.GetString()
                : null;
        }

        private static bool TryGetBool(JsonElement obj, string name, out bool result)
        {
            if (TryGetProperty(obj, name, out var el))
            {
                if (el.ValueKind == JsonValueKind.True)
                {
                    result = true;
                    return true;
                }
                if (el.ValueKind == JsonValueKind.False)
                {
                    result = false;
                    return true;
                }
            }
            result = false;
            return false;
        }
    }
}
