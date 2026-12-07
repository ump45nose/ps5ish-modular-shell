using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace ModularShell.Standalone
{
    /// <summary>聚合游戏源配置项（平台扫描开关、默认目录、Steam 可选远端同步参数）。</summary>
    public sealed class StandaloneGameSourceOptions
    {
        public const string DefaultEpicManifestsDirectory = @"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests";

        public bool ScanSteam { get; set; } = true;
        public bool ScanEpic { get; set; } = true;
        public bool ScanXbox { get; set; } = true;
        public string? SteamRoot { get; set; }
        public string EpicManifestsDirectory { get; set; } = DefaultEpicManifestsDirectory;
        public IReadOnlyList<string>? XboxScanRoots { get; set; }
        public string? SteamApiKey { get; set; }
        public string? SteamId64 { get; set; }
        public bool AutoSyncOwnedSteam { get; set; }
    }

    /// <summary>
    /// 独立版聚合游戏源：
    /// 整合 Steam（本地已安装 + 可选远端已购缓存）、Epic、Xbox 与本地手动游戏，
    /// 合并 LocalCatalogStore 收藏/隐藏/时长/最近游玩记录，并通过 GameSessionTracker 追踪会话。
    /// </summary>
    public sealed class StandaloneGameSource : IGameSource, IGameActions, IGameLibraryRefresh, IGameSessionEvents, IDisposable
    {
        private sealed class LaunchMetadata
        {
            public string? EpicLaunchUri { get; init; }
            public string? XboxAppUserModelId { get; init; }
            public string? ExecutablePath { get; init; }
            public string? Arguments { get; init; }
            public string? WorkingDirectory { get; init; }
            public string? ExpectedExecutableName { get; init; }
        }

        public static readonly TimeSpan DefaultLocalRefreshCooldown = TimeSpan.FromSeconds(60);
        public static readonly TimeSpan DefaultRemoteSteamRefreshCooldown = TimeSpan.FromMinutes(10);

        private readonly object gate = new object();
        private readonly SemaphoreSlim refreshGate = new SemaphoreSlim(1, 1);
        private readonly Func<DateTime> utcNow;
        private readonly LocalCatalogStore catalogStore;
        private readonly IProcessLauncher processLauncher;
        private readonly IWindowsRegistry? registry;
        private readonly IInstalledAppsInspector? installedAppsInspector;
        private readonly ISteamLibraryScanner steamScanner;
        private readonly EpicScanner epicScanner;
        private readonly XboxScanner xboxScanner;
        private readonly GameSessionTracker sessionTracker;
        private readonly bool ownsTracker;
        private readonly HttpMessageHandler? httpHandler;
        private readonly StandaloneGameSourceOptions options;

        private List<GameItem> cachedItems = new List<GameItem>();
        private Dictionary<string, LaunchMetadata> launchMap = new Dictionary<string, LaunchMetadata>(StringComparer.OrdinalIgnoreCase);
        private bool initialized;
        private bool disposed;
        private string? lastRefreshError;
        private DateTime? lastLocalRefreshUtc;
        private DateTime? lastRemoteRefreshUtc;

        public StandaloneGameSource(
            LocalCatalogStore catalogStore,
            IProcessLauncher processLauncher,
            IWindowsRegistry? registry = null,
            IProcessInspector? processInspector = null,
            IInstalledAppsInspector? installedAppsInspector = null,
            ISteamLibraryScanner? steamScanner = null,
            EpicScanner? epicScanner = null,
            XboxScanner? xboxScanner = null,
            GameSessionTracker? sessionTracker = null,
            HttpMessageHandler? httpHandler = null,
            StandaloneGameSourceOptions? options = null,
            Func<DateTime>? clock = null)
        {
            this.catalogStore = catalogStore ?? throw new ArgumentNullException(nameof(catalogStore));
            this.processLauncher = processLauncher ?? throw new ArgumentNullException(nameof(processLauncher));
            this.registry = registry;
            this.installedAppsInspector = installedAppsInspector;
            this.steamScanner = steamScanner ?? new SteamScanner(registry);
            this.epicScanner = epicScanner ?? new EpicScanner();
            this.xboxScanner = xboxScanner ?? new XboxScanner();
            this.httpHandler = httpHandler;
            this.options = options != null ? CloneOptions(options) : new StandaloneGameSourceOptions();
            this.utcNow = clock ?? (() => DateTime.UtcNow);

            if (sessionTracker != null)
            {
                this.sessionTracker = sessionTracker;
                ownsTracker = false;
            }
            else
            {
                this.sessionTracker = new GameSessionTracker(registry, processInspector, clock);
                ownsTracker = true;
            }

            this.sessionTracker.SessionChanged += OnTrackerSessionChanged;
            this.sessionTracker.SessionCompleted += OnTrackerSessionCompleted;
        }

        public event Action? LibraryChanged;
        public event Action<GameSessionState>? SessionChanged;

        /// <summary>供上层与测试读取当前关联的会话追踪器实例。</summary>
        public GameSessionTracker SessionTracker => sessionTracker;

        /// <summary>最近一次后台刷新远端同步发生错误时的诊断信息；成功时为 null。</summary>
        public string? LastRefreshError
        {
            get
            {
                lock (gate)
                {
                    return lastRefreshError;
                }
            }
        }

        /// <summary>返回当前聚合、去重、过滤隐藏并排序后的游戏列表快照。</summary>
        public IList<GameItem> Read()
        {
            lock (gate)
            {
                ThrowIfDisposedLocked();
                if (!initialized)
                {
                    var (items, metadata) = ScanLocalCatalog();
                    cachedItems = items;
                    launchMap = metadata;
                    initialized = true;
                }

                return cachedItems.Select(CloneGameItem).ToList();
            }
        }

        /// <summary>按平台路由拉起游戏并开始会话追踪。</summary>
        public void Start(GameItem item)
        {
            if (item == null)
                throw new ArgumentNullException(nameof(item));

            string key = LocalCatalogStore.BuildKey(item);
            LaunchMetadata? meta;

            lock (gate)
            {
                ThrowIfDisposedLocked();
                if (!initialized)
                {
                    var (items, metadata) = ScanLocalCatalog();
                    cachedItems = items;
                    launchMap = metadata;
                    initialized = true;
                }

                launchMap.TryGetValue(key, out meta);
            }

            string provider = (item.Provider ?? string.Empty).Trim().ToLowerInvariant();
            switch (provider)
            {
                case "steam":
                {
                    if (string.IsNullOrWhiteSpace(item.ItemId))
                        throw new InvalidOperationException("Steam 游戏缺少 AppID，无法启动。");
                    processLauncher.LaunchUri("steam://rungameid/" + item.ItemId.Trim());
                    sessionTracker.StartTracking(item);
                    break;
                }

                case "epic":
                {
                    string launchUri = meta != null && !string.IsNullOrWhiteSpace(meta.EpicLaunchUri)
                        ? meta.EpicLaunchUri
                        : EpicScanner.BuildLaunchUri(item.ItemId);
                    processLauncher.LaunchUri(launchUri);
                    sessionTracker.StartTracking(item, meta?.ExpectedExecutableName);
                    break;
                }

                case "xbox":
                {
                    string appUserModelId = meta != null && !string.IsNullOrWhiteSpace(meta.XboxAppUserModelId)
                        ? meta.XboxAppUserModelId
                        : (item.ItemId ?? string.Empty).Trim();
                    if (string.IsNullOrWhiteSpace(appUserModelId))
                        throw new InvalidOperationException("Xbox 游戏缺少应用包标识，无法启动。");
                    processLauncher.LaunchExecutable("explorer.exe", @"shell:AppsFolder\" + appUserModelId);
                    sessionTracker.StartTracking(item, meta?.ExpectedExecutableName);
                    break;
                }

                case "local":
                {
                    string? executablePath = meta?.ExecutablePath;
                    string? arguments = meta?.Arguments;
                    string? workingDirectory = meta?.WorkingDirectory;

                    if (string.IsNullOrWhiteSpace(executablePath))
                    {
                        var manual = catalogStore.GetSnapshot().ManualGames.FirstOrDefault(g =>
                            string.Equals(g.Id, item.ItemId, StringComparison.OrdinalIgnoreCase));
                        if (manual != null)
                        {
                            executablePath = manual.ExecutablePath;
                            arguments = manual.Arguments;
                            workingDirectory = manual.WorkingDirectory;
                        }
                    }

                    if (string.IsNullOrWhiteSpace(executablePath))
                        throw new InvalidOperationException("本地游戏缺少可执行文件路径，无法启动。");

                    string? resolvedWorkingDir = !string.IsNullOrWhiteSpace(workingDirectory)
                        ? workingDirectory
                        : ExtractDirectoryName(executablePath);

                    processLauncher.LaunchExecutable(executablePath, arguments, resolvedWorkingDir);
                    sessionTracker.StartTracking(item, ExtractFileName(executablePath));
                    break;
                }

                default:
                    throw new NotSupportedException("不支持的游戏来源：" + item.Provider);
            }
        }

        /// <summary>触发平台安装（当前支持 Steam 未安装游戏）。</summary>
        public void Install(GameItem item)
        {
            if (item == null)
                throw new ArgumentNullException(nameof(item));

            if (string.Equals(item.Provider, "steam", StringComparison.OrdinalIgnoreCase))
            {
                if (string.IsNullOrWhiteSpace(item.ItemId))
                    throw new InvalidOperationException("Steam 游戏缺少 AppID，无法安装。");
                processLauncher.LaunchUri("steam://install/" + item.ItemId.Trim());
                return;
            }

            throw new NotSupportedException($"平台 {item.Provider} 暂不支持远程安装。");
        }

        /// <summary>更新收藏状态并写回 LocalCatalogStore，同时同步内存条目。</summary>
        public void SetFavorite(GameItem item, bool favorite)
        {
            if (item == null)
                throw new ArgumentNullException(nameof(item));

            string key = LocalCatalogStore.BuildKey(item);
            catalogStore.SetFavorite(key, favorite);
            item.Favorite = favorite;

            bool changed = false;
            lock (gate)
            {
                ThrowIfDisposedLocked();
                var cached = cachedItems.FirstOrDefault(g =>
                    string.Equals(LocalCatalogStore.BuildKey(g), key, StringComparison.OrdinalIgnoreCase));
                if (cached != null && cached.Favorite != favorite)
                {
                    cached.Favorite = favorite;
                    changed = true;
                }
            }

            if (changed)
                LibraryChanged?.Invoke();
        }

        /// <summary>
        /// 将任意平台游戏条目映射为快捷面板兼容的稳定 ID：
        /// 空条目返回 "home"；已是合法 GUID 返回标准 "D" 格式；其余基于 (Provider, SourceInstance, ItemId) 的 SHA-256 前 16 字节构造确定性 GUID。
        /// </summary>
        public static string ToQuickPanelId(GameItem? item)
        {
            if (item == null || string.IsNullOrWhiteSpace(item.ItemId))
                return "home";

            string trimmedId = item.ItemId.Trim();
            if (Guid.TryParse(trimmedId, out Guid existingGuid))
                return existingGuid.ToString("D");

            string provider = (item.Provider ?? string.Empty).Trim().ToLowerInvariant();
            string sourceInstance = (item.SourceInstance ?? string.Empty).Trim().ToLowerInvariant();
            string canonical = provider + "\0" + sourceInstance + "\0" + trimmedId;
            byte[] hash = SHA256.HashData(Encoding.UTF8.GetBytes(canonical));
            return new Guid(hash.AsSpan(0, 16)).ToString("D");
        }

        /// <summary>
        /// 重新扫描各启用平台（默认带单飞保护与冷却节流：本地 60 秒、Steam 远端 10 分钟）。
        /// 仅在最终列表发生变化时触发 LibraryChanged。
        /// </summary>
        public Task RefreshAsync(CancellationToken token) => RefreshAsync(token, force: false);

        /// <summary>
        /// 重新扫描各启用平台；<paramref name="force"/> 为 true 时跳过冷却窗口立即重扫。
        /// </summary>
        public async Task RefreshAsync(CancellationToken token, bool force)
        {
            token.ThrowIfCancellationRequested();

            lock (gate)
            {
                if (disposed)
                    return;
            }

            if (!refreshGate.Wait(0))
                return;

            try
            {
                token.ThrowIfCancellationRequested();
                DateTime nowUtc = NormalizeUtc(utcNow());

                bool localInCooldown;
                bool remoteInCooldown;
                lock (gate)
                {
                    if (disposed)
                        return;

                    localInCooldown = !force
                        && lastLocalRefreshUtc.HasValue
                        && IsWithinDuration(nowUtc, lastLocalRefreshUtc.Value, DefaultLocalRefreshCooldown);
                    remoteInCooldown = !force
                        && lastRemoteRefreshUtc.HasValue
                        && IsWithinDuration(nowUtc, lastRemoteRefreshUtc.Value, DefaultRemoteSteamRefreshCooldown);
                }

                bool remoteEnabled = options.ScanSteam
                    && options.AutoSyncOwnedSteam
                    && !string.IsNullOrWhiteSpace(options.SteamApiKey)
                    && !string.IsNullOrWhiteSpace(options.SteamId64);

                bool shouldRunRemote = remoteEnabled && !remoteInCooldown;
                bool shouldRunLocal = !localInCooldown || shouldRunRemote;
                if (!shouldRunLocal)
                    return;

                string? remoteError = null;
                bool remoteAttempted = false;
                if (shouldRunRemote)
                {
                    remoteAttempted = true;
                    try
                    {
                        var remoteGames = await steamScanner.FetchOwnedAsync(
                            options.SteamApiKey!,
                            options.SteamId64!,
                            httpHandler,
                            token).ConfigureAwait(false);
                        catalogStore.UpdateRemoteSteamCache(remoteGames);
                    }
                    catch (OperationCanceledException) when (token.IsCancellationRequested)
                    {
                        throw;
                    }
                    catch (Exception ex)
                    {
                        remoteError = SteamScanner.RedactSensitiveText(ex.Message, options.SteamApiKey);
                    }

                    DateTime remoteDoneUtc = NormalizeUtc(utcNow());
                    lock (gate)
                    {
                        if (!disposed)
                            lastRemoteRefreshUtc = remoteDoneUtc;
                    }
                }

                token.ThrowIfCancellationRequested();
                var (scannedItems, scannedMetadata) = ScanLocalCatalog();
                DateTime localDoneUtc = NormalizeUtc(utcNow());

                bool changed;
                lock (gate)
                {
                    if (disposed)
                        return;

                    if (remoteAttempted)
                        lastRefreshError = remoteError;
                    else if (!remoteEnabled)
                        lastRefreshError = null;

                    lastLocalRefreshUtc = localDoneUtc;
                    changed = !initialized || !AreSnapshotsEqual(cachedItems, scannedItems);
                    cachedItems = scannedItems;
                    launchMap = scannedMetadata;
                    initialized = true;
                }

                if (changed)
                    LibraryChanged?.Invoke();
            }
            finally
            {
                refreshGate.Release();
            }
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

        public void Dispose()
        {
            lock (gate)
            {
                if (disposed)
                    return;
                disposed = true;
            }

            sessionTracker.SessionChanged -= OnTrackerSessionChanged;
            sessionTracker.SessionCompleted -= OnTrackerSessionCompleted;
            if (ownsTracker)
                sessionTracker.Dispose();
        }

        private void OnTrackerSessionChanged(GameSessionState state)
        {
            SessionChanged?.Invoke(state);
        }

        private void OnTrackerSessionCompleted(GameItem item, ulong addedSeconds, DateTime endedUtc)
        {
            string key = LocalCatalogStore.BuildKey(item);
            var snapshot = catalogStore.GetSnapshot();
            ulong currentOverrideSeconds = snapshot.Overrides.TryGetValue(key, out var existingOverride)
                ? existingOverride.PlaytimeSeconds
                : 0UL;

            // 若 Steam 远端游玩时长高于本地基线，先对齐基线再累加本次会话时长，避免新会话时长被 Math.Max 吞掉。
            ulong knownBaseline = item.Playtime;
            lock (gate)
            {
                var cached = cachedItems.FirstOrDefault(g =>
                    string.Equals(LocalCatalogStore.BuildKey(g), key, StringComparison.OrdinalIgnoreCase));
                if (cached != null && cached.Playtime > knownBaseline)
                    knownBaseline = cached.Playtime;
            }

            ulong deltaToRecord;
            if (knownBaseline > currentOverrideSeconds)
            {
                ulong gap = knownBaseline - currentOverrideSeconds;
                deltaToRecord = ulong.MaxValue - gap < addedSeconds ? ulong.MaxValue : gap + addedSeconds;
            }
            else
            {
                deltaToRecord = addedSeconds;
            }

            catalogStore.RecordSession(key, deltaToRecord, endedUtc);

            ulong updatedTotal = ulong.MaxValue - currentOverrideSeconds < deltaToRecord
                ? ulong.MaxValue
                : currentOverrideSeconds + deltaToRecord;

            item.Playtime = Math.Max(item.Playtime, updatedTotal);
            if (!item.LastActivity.HasValue || endedUtc > item.LastActivity.Value)
                item.LastActivity = endedUtc;

            bool notify = false;
            lock (gate)
            {
                if (!disposed)
                {
                    var cached = cachedItems.FirstOrDefault(g =>
                        string.Equals(LocalCatalogStore.BuildKey(g), key, StringComparison.OrdinalIgnoreCase));
                    if (cached != null)
                    {
                        cached.Playtime = Math.Max(cached.Playtime, updatedTotal);
                        if (!cached.LastActivity.HasValue || endedUtc > cached.LastActivity.Value)
                            cached.LastActivity = endedUtc;
                        cachedItems = SortItems(cachedItems);
                        notify = true;
                    }
                }
            }

            if (notify)
                LibraryChanged?.Invoke();
        }

        private (List<GameItem> Items, Dictionary<string, LaunchMetadata> Metadata) ScanLocalCatalog()
        {
            var catalog = catalogStore.GetSnapshot();
            var aggregated = new List<GameItem>();
            var metadata = new Dictionary<string, LaunchMetadata>(StringComparer.OrdinalIgnoreCase);
            var seenKeys = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

            void TryAddItem(GameItem item, LaunchMetadata? meta)
            {
                if (item == null || string.IsNullOrWhiteSpace(item.ItemId))
                    return;

                string key = LocalCatalogStore.BuildKey(item);
                if (!seenKeys.Add(key))
                    return;

                if (catalog.Overrides.TryGetValue(key, out var ov) && ov != null)
                {
                    if (ov.Hidden)
                        return;

                    item.Favorite = ov.Favorite;
                    if (ov.PlaytimeSeconds > item.Playtime)
                        item.Playtime = ov.PlaytimeSeconds;
                    if (ov.LastActivityUtc.HasValue
                        && (!item.LastActivity.HasValue || ov.LastActivityUtc.Value > item.LastActivity.Value))
                    {
                        item.LastActivity = ov.LastActivityUtc;
                    }
                }

                aggregated.Add(item);
                if (meta != null)
                    metadata[key] = meta;
            }

            // 1. Steam（本地已安装 + 本地缓存的远端未安装库）
            if (options.ScanSteam)
            {
                IReadOnlyList<GameItem> installedSteam = SafeScan(() => steamScanner.ScanInstalled(options.SteamRoot));
                string? resolvedSteamRoot = ResolveSteamRootForAssets();
                IReadOnlyList<GameItem> mergedSteam = SteamScanner.MergeOwnedGames(
                    installedSteam,
                    catalog.RemoteSteamGames,
                    resolvedSteamRoot);

                foreach (var game in mergedSteam)
                    TryAddItem(CloneGameItem(game), null);
            }

            // 2. Epic（免登录本地 *.item 清单）
            if (options.ScanEpic && !string.IsNullOrWhiteSpace(options.EpicManifestsDirectory))
            {
                IReadOnlyList<EpicGameEntry> epicEntries = SafeScan(() => epicScanner.ScanEntries(options.EpicManifestsDirectory));
                foreach (var entry in epicEntries)
                {
                    TryAddItem(CloneGameItem(entry.Item), new LaunchMetadata
                    {
                        EpicLaunchUri = entry.LaunchUri,
                        ExpectedExecutableName = ExtractFileName(entry.LaunchExecutable)
                    });
                }
            }

            // 3. Xbox（免登录本地 XboxGames + AppX 映射）
            if (options.ScanXbox && installedAppsInspector != null)
            {
                IReadOnlyList<string> roots = options.XboxScanRoots ?? DiscoverDefaultXboxRoots();
                IReadOnlyList<XboxGameEntry> xboxEntries = SafeScan(() => xboxScanner.ScanEntries(roots, installedAppsInspector));
                foreach (var entry in xboxEntries)
                {
                    TryAddItem(CloneGameItem(entry.Item), new LaunchMetadata
                    {
                        XboxAppUserModelId = entry.PackageFamilyName + "!" + entry.ExecutableId,
                        ExpectedExecutableName = ExtractFileName(entry.ExecutableName)
                    });
                }
            }

            // 4. 手动添加的本地游戏
            foreach (var manual in catalog.ManualGames)
            {
                if (manual == null || string.IsNullOrWhiteSpace(manual.Id) || string.IsNullOrWhiteSpace(manual.Title))
                    continue;

                string? installDir = !string.IsNullOrWhiteSpace(manual.WorkingDirectory)
                    ? manual.WorkingDirectory
                    : ExtractDirectoryName(manual.ExecutablePath);

                var localItem = new GameItem
                {
                    Provider = "local",
                    SourceInstance = "local",
                    ItemId = manual.Id,
                    SourceId = manual.Id,
                    Title = manual.Title,
                    Platform = string.IsNullOrWhiteSpace(manual.Platform) ? "PC" : manual.Platform,
                    IsInstalled = true,
                    CanStart = true,
                    CanInstall = false,
                    InstallDirectory = installDir,
                    CoverPath = manual.CoverPath,
                    BackgroundPath = manual.BackgroundPath
                };

                TryAddItem(localItem, new LaunchMetadata
                {
                    ExecutablePath = manual.ExecutablePath,
                    Arguments = manual.Arguments,
                    WorkingDirectory = manual.WorkingDirectory,
                    ExpectedExecutableName = ExtractFileName(manual.ExecutablePath)
                });
            }

            return (SortItems(aggregated), metadata);
        }

        private string? ResolveSteamRootForAssets()
        {
            if (!string.IsNullOrWhiteSpace(options.SteamRoot))
                return options.SteamRoot;

            try
            {
                return registry?.GetCurrentUserString(SteamScanner.SteamRegistrySubKey, SteamScanner.SteamPathValueName);
            }
            catch
            {
                return null;
            }
        }

        private static IReadOnlyList<string> DiscoverDefaultXboxRoots()
        {
            var roots = new List<string>();
            try
            {
                foreach (var drive in DriveInfo.GetDrives())
                {
                    try
                    {
                        if (!drive.IsReady)
                            continue;
                        string candidate = Path.Combine(drive.RootDirectory.FullName, "XboxGames");
                        if (Directory.Exists(candidate))
                            roots.Add(candidate);
                    }
                    catch
                    {
                    }
                }
            }
            catch
            {
            }

            return roots;
        }

        private static IReadOnlyList<T> SafeScan<T>(Func<IReadOnlyList<T>> scanner)
        {
            try
            {
                return scanner() ?? Array.Empty<T>();
            }
            catch
            {
                return Array.Empty<T>();
            }
        }

        private static List<GameItem> SortItems(IEnumerable<GameItem> items)
        {
            return items
                .OrderByDescending(i => i.LastActivity.HasValue)
                .ThenByDescending(i => i.LastActivity ?? DateTime.MinValue)
                .ThenBy(i => i.Title ?? string.Empty, StringComparer.OrdinalIgnoreCase)
                .ThenBy(i => i.ItemId ?? string.Empty, StringComparer.OrdinalIgnoreCase)
                .ToList();
        }

        private static bool AreSnapshotsEqual(IReadOnlyList<GameItem> left, IReadOnlyList<GameItem> right)
        {
            if (left.Count != right.Count)
                return false;

            for (int i = 0; i < left.Count; i++)
            {
                var a = left[i];
                var b = right[i];
                if (!string.Equals(a.Provider, b.Provider, StringComparison.OrdinalIgnoreCase)
                    || !string.Equals(a.SourceInstance, b.SourceInstance, StringComparison.OrdinalIgnoreCase)
                    || !string.Equals(a.ItemId, b.ItemId, StringComparison.Ordinal)
                    || !string.Equals(a.Title, b.Title, StringComparison.Ordinal)
                    || !string.Equals(a.CoverPath, b.CoverPath, StringComparison.Ordinal)
                    || !string.Equals(a.BackgroundPath, b.BackgroundPath, StringComparison.Ordinal)
                    || a.IsInstalled != b.IsInstalled
                    || a.LastActivity != b.LastActivity
                    || !string.Equals(a.Platform, b.Platform, StringComparison.Ordinal)
                    || !string.Equals(a.Description, b.Description, StringComparison.Ordinal)
                    || !string.Equals(a.SourceId, b.SourceId, StringComparison.Ordinal)
                    || !string.Equals(a.InstallDirectory, b.InstallDirectory, StringComparison.Ordinal)
                    || a.Playtime != b.Playtime
                    || a.Favorite != b.Favorite
                    || a.CanStart != b.CanStart
                    || a.CanInstall != b.CanInstall)
                {
                    return false;
                }
            }

            return true;
        }

        private static string? ExtractFileName(string? path)
        {
            if (string.IsNullOrWhiteSpace(path))
                return null;
            string trimmed = path.Trim();
            int slash = trimmed.LastIndexOfAny(new[] { '/', '\\' });
            string file = slash >= 0 ? trimmed.Substring(slash + 1) : trimmed;
            return string.IsNullOrWhiteSpace(file) ? null : file;
        }

        private static string? ExtractDirectoryName(string? path)
        {
            if (string.IsNullOrWhiteSpace(path))
                return null;
            string trimmed = path.Trim();
            int slash = trimmed.LastIndexOfAny(new[] { '/', '\\' });
            if (slash <= 0)
                return null;
            return trimmed.Substring(0, slash);
        }

        private void ThrowIfDisposedLocked()
        {
            if (disposed)
                throw new ObjectDisposedException(nameof(StandaloneGameSource));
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

        private static StandaloneGameSourceOptions CloneOptions(StandaloneGameSourceOptions source)
        {
            return new StandaloneGameSourceOptions
            {
                ScanSteam = source.ScanSteam,
                ScanEpic = source.ScanEpic,
                ScanXbox = source.ScanXbox,
                SteamRoot = source.SteamRoot,
                EpicManifestsDirectory = source.EpicManifestsDirectory,
                XboxScanRoots = source.XboxScanRoots != null ? source.XboxScanRoots.ToArray() : null,
                SteamApiKey = source.SteamApiKey,
                SteamId64 = source.SteamId64,
                AutoSyncOwnedSteam = source.AutoSyncOwnedSteam
            };
        }
    }
}
