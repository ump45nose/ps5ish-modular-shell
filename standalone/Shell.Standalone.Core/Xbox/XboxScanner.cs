using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Xml;
using System.Xml.Linq;

namespace ModularShell.Standalone
{
    /// <summary>MicrosoftGame.config 中的单条可执行项定义。</summary>
    public sealed class XboxExecutableInfo
    {
        public XboxExecutableInfo(string id, string? name, string? targetDeviceFamily = null, bool isDevOnly = false)
        {
            Id = id ?? string.Empty;
            Name = name;
            TargetDeviceFamily = targetDeviceFamily;
            IsDevOnly = isDevOnly;
        }

        public string Id { get; }
        public string? Name { get; }
        public string? TargetDeviceFamily { get; }
        public bool IsDevOnly { get; }
    }

    /// <summary>Xbox 本地扫描出的完整条目（包含展示模型、应用包全名与可执行项列表）。</summary>
    public sealed class XboxGameEntry
    {
        public XboxGameEntry(
            GameItem item,
            string packageFamilyName,
            string executableId,
            string? executableName,
            IReadOnlyList<XboxExecutableInfo> executables)
        {
            Item = item ?? throw new ArgumentNullException(nameof(item));
            PackageFamilyName = packageFamilyName ?? string.Empty;
            ExecutableId = executableId ?? string.Empty;
            ExecutableName = executableName;
            Executables = executables ?? Array.Empty<XboxExecutableInfo>();
        }

        public GameItem Item { get; }
        public string PackageFamilyName { get; }
        public string ExecutableId { get; }
        public string? ExecutableName { get; }
        public IReadOnlyList<XboxExecutableInfo> Executables { get; }
    }

    /// <summary>Xbox / Microsoft Store 免登录本地扫描器：解析 MicrosoftGame.config XML 并关联系统应用包。</summary>
    public sealed class XboxScanner
    {
        private const string ConfigFileName = "MicrosoftGame.config";

        /// <summary>扫描指定根目录与系统已安装应用包，返回可启动的 Xbox 游戏列表。</summary>
        public IReadOnlyList<GameItem> ScanInstalled(IEnumerable<string>? scanRoots, IInstalledAppsInspector apps)
        {
            var entries = ScanEntries(scanRoots, apps);
            if (entries.Count == 0)
                return Array.Empty<GameItem>();

            var items = new List<GameItem>(entries.Count);
            foreach (var entry in entries)
                items.Add(entry.Item);
            return items;
        }

        /// <summary>扫描并返回包含包全名与可执行项信息的完整 Xbox 游戏条目。</summary>
        public IReadOnlyList<XboxGameEntry> ScanEntries(IEnumerable<string>? scanRoots, IInstalledAppsInspector apps)
        {
            if (apps == null)
                throw new ArgumentNullException(nameof(apps));

            var installedApps = apps.ListInstalledApps() ?? Array.Empty<InstalledAppInfo>();
            var appsByPath = new Dictionary<string, InstalledAppInfo>(StringComparer.OrdinalIgnoreCase);
            var appsByIdentity = new Dictionary<string, InstalledAppInfo>(StringComparer.OrdinalIgnoreCase);

            foreach (var app in installedApps)
            {
                if (app == null || string.IsNullOrWhiteSpace(app.PackageFamilyName))
                    continue;

                if (!string.IsNullOrWhiteSpace(app.InstallLocation))
                {
                    string normalizedLoc = NormalizeDirectoryPath(app.InstallLocation);
                    if (!appsByPath.ContainsKey(normalizedLoc))
                        appsByPath[normalizedLoc] = app;
                }

                string identityPrefix = ExtractIdentityPrefix(app.PackageFamilyName);
                if (!string.IsNullOrWhiteSpace(identityPrefix) && !appsByIdentity.ContainsKey(identityPrefix))
                    appsByIdentity[identityPrefix] = app;
            }

            var configPaths = CollectConfigPaths(scanRoots, installedApps);
            var seenItemIds = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var results = new List<XboxGameEntry>();

            foreach (string configPath in configPaths)
            {
                var entry = TryParseConfig(configPath, appsByPath, appsByIdentity);
                if (entry == null)
                    continue;

                if (seenItemIds.Add(entry.Item.ItemId))
                    results.Add(entry);
            }

            return results;
        }

        private static List<string> CollectConfigPaths(
            IEnumerable<string>? scanRoots,
            IReadOnlyList<InstalledAppInfo> installedApps)
        {
            var found = new List<string>();
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

            void TryAddFile(string path)
            {
                if (!File.Exists(path))
                    return;
                string full = Path.GetFullPath(path);
                if (seen.Add(full))
                    found.Add(full);
            }

            void ProbeGameDirectory(string dir)
            {
                if (string.IsNullOrWhiteSpace(dir) || !Directory.Exists(dir))
                    return;

                TryAddFile(Path.Combine(dir, ConfigFileName));
                TryAddFile(Path.Combine(dir, "Content", ConfigFileName));
            }

            foreach (var app in installedApps)
            {
                if (app != null && !string.IsNullOrWhiteSpace(app.InstallLocation))
                    ProbeGameDirectory(app.InstallLocation);
            }

            if (scanRoots != null)
            {
                foreach (string root in scanRoots)
                {
                    if (string.IsNullOrWhiteSpace(root) || !Directory.Exists(root))
                        continue;

                    ProbeGameDirectory(root);

                    IEnumerable<string> subDirs;
                    try
                    {
                        subDirs = Directory.EnumerateDirectories(root).OrderBy(d => d, StringComparer.OrdinalIgnoreCase);
                    }
                    catch (IOException)
                    {
                        continue;
                    }
                    catch (UnauthorizedAccessException)
                    {
                        continue;
                    }

                    foreach (string subDir in subDirs)
                        ProbeGameDirectory(subDir);
                }
            }

            return found;
        }

        private static XboxGameEntry? TryParseConfig(
            string configPath,
            Dictionary<string, InstalledAppInfo> appsByPath,
            Dictionary<string, InstalledAppInfo> appsByIdentity)
        {
            XDocument doc;
            try
            {
                var settings = new XmlReaderSettings
                {
                    DtdProcessing = DtdProcessing.Prohibit,
                    XmlResolver = null
                };
                using var stream = File.OpenRead(configPath);
                using var reader = XmlReader.Create(stream, settings);
                doc = XDocument.Load(reader);
            }
            catch (XmlException)
            {
                return null;
            }
            catch (IOException)
            {
                return null;
            }
            catch (UnauthorizedAccessException)
            {
                return null;
            }

            var root = doc.Root;
            if (root == null)
                return null;

            string configDir = Path.GetDirectoryName(configPath) ?? string.Empty;
            string gameRootDir = ResolveGameRootDirectory(configDir);

            var identityEl = FindChildElement(root, "Identity");
            string? identityName = GetAttributeValue(identityEl, "Name")?.Trim();

            InstalledAppInfo? matchedApp = MatchInstalledApp(configDir, gameRootDir, identityName, appsByPath, appsByIdentity);
            if (matchedApp == null || string.IsNullOrWhiteSpace(matchedApp.PackageFamilyName))
                return null;

            var executables = ParseExecutables(root);
            var primaryExecutable = SelectPrimaryExecutable(executables);
            if (primaryExecutable == null || string.IsNullOrWhiteSpace(primaryExecutable.Id))
                return null;

            var visualsEl = FindChildElement(root, "ShellVisuals");
            string title = ResolveDisplayName(
                GetAttributeValue(visualsEl, "DefaultDisplayName"),
                matchedApp.DisplayName,
                gameRootDir);

            string? coverPath = ResolveFirstExistingRelativeAsset(
                configDir,
                gameRootDir,
                GetAttributeValue(visualsEl, "Square480x480Logo"),
                GetAttributeValue(visualsEl, "Square150x150Logo"),
                GetAttributeValue(visualsEl, "StoreLogo"),
                GetAttributeValue(visualsEl, "Square44x44Logo"));

            string? backgroundPath = ResolveFirstExistingRelativeAsset(
                configDir,
                gameRootDir,
                GetAttributeValue(visualsEl, "SplashScreenImage"));

            string itemId = matchedApp.PackageFamilyName.Trim() + "!" + primaryExecutable.Id.Trim();
            string installDir = Directory.Exists(gameRootDir) ? gameRootDir : configDir;

            var item = new GameItem
            {
                Provider = "xbox",
                SourceInstance = "local",
                ItemId = itemId,
                SourceId = !string.IsNullOrWhiteSpace(identityName) ? identityName : matchedApp.PackageFamilyName.Trim(),
                Title = title,
                Platform = "Xbox",
                IsInstalled = true,
                CanStart = true,
                CanInstall = false,
                InstallDirectory = installDir,
                CoverPath = coverPath,
                BackgroundPath = backgroundPath
            };

            return new XboxGameEntry(
                item,
                matchedApp.PackageFamilyName.Trim(),
                primaryExecutable.Id.Trim(),
                primaryExecutable.Name,
                executables);
        }

        private static InstalledAppInfo? MatchInstalledApp(
            string configDir,
            string gameRootDir,
            string? identityName,
            Dictionary<string, InstalledAppInfo> appsByPath,
            Dictionary<string, InstalledAppInfo> appsByIdentity)
        {
            string normalizedConfig = NormalizeDirectoryPath(configDir);
            if (appsByPath.TryGetValue(normalizedConfig, out var byConfigDir))
                return byConfigDir;

            string normalizedRoot = NormalizeDirectoryPath(gameRootDir);
            if (appsByPath.TryGetValue(normalizedRoot, out var byRootDir))
                return byRootDir;

            if (!string.IsNullOrWhiteSpace(identityName) && appsByIdentity.TryGetValue(identityName, out var byIdentity))
                return byIdentity;

            return null;
        }

        private static List<XboxExecutableInfo> ParseExecutables(XElement root)
        {
            var list = new List<XboxExecutableInfo>();
            var execListEl = FindChildElement(root, "ExecutableList");
            if (execListEl == null)
                return list;

            foreach (var child in execListEl.Elements())
            {
                if (!string.Equals(child.Name.LocalName, "Executable", StringComparison.OrdinalIgnoreCase))
                    continue;

                string id = GetAttributeValue(child, "Id")?.Trim() ?? string.Empty;
                string? name = GetAttributeValue(child, "Name")?.Trim();
                string? targetDeviceFamily = GetAttributeValue(child, "TargetDeviceFamily")?.Trim();
                bool isDevOnly = string.Equals(GetAttributeValue(child, "IsDevOnly")?.Trim(), "true", StringComparison.OrdinalIgnoreCase);

                if (string.IsNullOrWhiteSpace(id))
                    continue;

                list.Add(new XboxExecutableInfo(id, name, targetDeviceFamily, isDevOnly));
            }

            return list;
        }

        private static XboxExecutableInfo? SelectPrimaryExecutable(List<XboxExecutableInfo> executables)
        {
            if (executables.Count == 0)
                return null;

            var nonDev = executables.Where(e => !e.IsDevOnly).ToList();
            var candidates = nonDev.Count > 0 ? nonDev : executables;

            // 优先选择明确针对 PC 或未限制设备家族的可执行项
            var pcCompatible = candidates
                .Where(e => string.IsNullOrWhiteSpace(e.TargetDeviceFamily)
                    || string.Equals(e.TargetDeviceFamily, "PC", StringComparison.OrdinalIgnoreCase))
                .ToList();

            var pool = pcCompatible.Count > 0 ? pcCompatible : candidates;
            var withExeName = pool.FirstOrDefault(e => !string.IsNullOrWhiteSpace(e.Name));
            return withExeName ?? pool[0];
        }

        private static string ResolveDisplayName(string? configDefaultDisplayName, string? appDisplayName, string gameRootDir)
        {
            if (IsUsableDisplayName(configDefaultDisplayName))
                return configDefaultDisplayName!.Trim();

            if (IsUsableDisplayName(appDisplayName))
                return appDisplayName!.Trim();

            string folderName = Path.GetFileName(gameRootDir.TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar));
            return string.IsNullOrWhiteSpace(folderName) ? "Xbox Game" : folderName;
        }

        private static bool IsUsableDisplayName(string? value)
        {
            if (string.IsNullOrWhiteSpace(value))
                return false;
            return !value.Trim().StartsWith("ms-resource:", StringComparison.OrdinalIgnoreCase);
        }

        private static string? ResolveFirstExistingRelativeAsset(
            string configDir,
            string gameRootDir,
            params string?[] relativeCandidates)
        {
            string boundaryRoot = NormalizeDirectoryPath(gameRootDir);
            if (string.IsNullOrWhiteSpace(boundaryRoot))
                return null;
            string boundaryPrefix = boundaryRoot + Path.DirectorySeparatorChar;

            foreach (string? raw in relativeCandidates)
            {
                if (string.IsNullOrWhiteSpace(raw))
                    continue;

                string normalized = raw.Trim()
                    .Replace('\\', Path.DirectorySeparatorChar)
                    .Replace('/', Path.DirectorySeparatorChar)
                    .TrimStart(Path.DirectorySeparatorChar);

                if (string.IsNullOrWhiteSpace(normalized))
                    continue;

                string? fromConfig = TryResolveWithinBoundary(configDir, boundaryPrefix, normalized);
                if (fromConfig != null)
                    return fromConfig;

                if (!string.Equals(gameRootDir, configDir, StringComparison.OrdinalIgnoreCase))
                {
                    string? fromRoot = TryResolveWithinBoundary(gameRootDir, boundaryPrefix, normalized);
                    if (fromRoot != null)
                        return fromRoot;
                }
            }

            return null;
        }

        private static string? TryResolveWithinBoundary(string baseDir, string boundaryPrefix, string normalizedRelative)
        {
            if (Path.IsPathRooted(normalizedRelative) || (normalizedRelative.Length >= 2 && normalizedRelative[1] == ':'))
                return null;

            try
            {
                string candidate = Path.GetFullPath(Path.Combine(baseDir, normalizedRelative));
                if (!candidate.StartsWith(boundaryPrefix, StringComparison.OrdinalIgnoreCase))
                    return null;
                return File.Exists(candidate) ? candidate : null;
            }
            catch (Exception)
            {
                return null;
            }
        }

        private static string ResolveGameRootDirectory(string configDir)
        {
            string trimmed = configDir.TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
            string leaf = Path.GetFileName(trimmed);
            if (string.Equals(leaf, "Content", StringComparison.OrdinalIgnoreCase))
            {
                string? parent = Path.GetDirectoryName(trimmed);
                if (!string.IsNullOrWhiteSpace(parent))
                    return parent;
            }
            return trimmed;
        }

        private static string ExtractIdentityPrefix(string packageFamilyName)
        {
            string trimmed = packageFamilyName.Trim();
            int underscore = trimmed.LastIndexOf('_');
            return underscore > 0 ? trimmed.Substring(0, underscore) : trimmed;
        }

        private static string NormalizeDirectoryPath(string path)
        {
            try
            {
                return Path.GetFullPath(path.Trim()).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
            }
            catch (Exception)
            {
                return path.Trim().TrimEnd('/', '\\');
            }
        }

        private static XElement? FindChildElement(XElement parent, string localName)
        {
            return parent.Elements().FirstOrDefault(e =>
                string.Equals(e.Name.LocalName, localName, StringComparison.OrdinalIgnoreCase));
        }

        private static string? GetAttributeValue(XElement? element, string localName)
        {
            if (element == null)
                return null;
            return element.Attributes().FirstOrDefault(a =>
                string.Equals(a.Name.LocalName, localName, StringComparison.OrdinalIgnoreCase))?.Value;
        }
    }
}
