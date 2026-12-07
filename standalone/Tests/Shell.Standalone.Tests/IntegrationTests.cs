#nullable enable
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using ModularShell;
using ModularShell.Standalone;
using Xunit;

namespace Shell.Standalone.Tests
{
    /// <summary>
    /// 阶段 4 端到端集成回归：完整串联多平台扫描、游戏库聚合、预览静音、手柄控制、
    /// 会话生命周期与游玩时长落盘、Steam 奖杯缓存回退、插件故障隔离及安全模式降级。
    /// </summary>
    public sealed class IntegrationTests
    {
        private static string FindRepoRoot()
        {
            var dir = new DirectoryInfo(AppContext.BaseDirectory);
            while (dir != null)
            {
                if (File.Exists(Path.Combine(dir.FullName, "ModularShell.Standalone.sln")))
                    return dir.FullName;
                dir = dir.Parent;
            }
            throw new DirectoryNotFoundException("未找到仓库根目录 ModularShell.Standalone.sln");
        }

        private static string CreateTempDir(string prefix)
        {
            string path = Path.Combine(Path.GetTempPath(), "modular-shell-tests", prefix + "-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(path);
            return path;
        }

        private static void TryDelete(string path)
        {
            try
            {
                if (Directory.Exists(path))
                    Directory.Delete(path, true);
            }
            catch
            {
            }
        }

        private static async Task WaitUntilAsync(Func<bool> condition, TimeSpan timeout)
        {
            DateTime deadline = DateTime.UtcNow + timeout;
            while (!condition() && DateTime.UtcNow < deadline)
            {
                await Task.Delay(10);
            }
        }

        private sealed class FakeClock
        {
            public DateTime UtcNow { get; set; }
            public FakeClock(DateTime initialUtc) { UtcNow = initialUtc; }
            public void AdvanceSeconds(double seconds) => UtcNow = UtcNow.AddSeconds(seconds);
            public void Advance(TimeSpan delta) => UtcNow = UtcNow.Add(delta);
        }

        private sealed class FakeWindowsRegistry : IWindowsRegistry
        {
            private readonly Dictionary<string, string> strings = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            private readonly Dictionary<string, int> ints = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);

            public void SetString(string subKey, string valueName, string value) => strings[$"{subKey}|{valueName}"] = value;
            public void SetInt(string subKey, string valueName, int value) => ints[$"{subKey}|{valueName}"] = value;

            public string? GetCurrentUserString(string subKey, string valueName) =>
                strings.TryGetValue($"{subKey}|{valueName}", out var value) ? value : null;

            public int? GetCurrentUserInt(string subKey, string valueName) =>
                ints.TryGetValue($"{subKey}|{valueName}", out var value) ? value : (int?)null;
        }

        private sealed class FakeProcessInspector : IProcessInspector
        {
            public List<ProcessEntry> Processes { get; set; } = new List<ProcessEntry>();
            public IReadOnlyList<ProcessEntry> ListProcesses() => Processes.ToList();
        }

        private sealed class FakeProcessLauncher : IProcessLauncher
        {
            public List<string> LaunchedUris { get; } = new List<string>();
            public List<(string Executable, string? Arguments, string? WorkingDirectory)> LaunchedExecutables { get; } =
                new List<(string, string?, string?)>();

            public void LaunchUri(string uri) => LaunchedUris.Add(uri);

            public void LaunchExecutable(string executablePath, string? arguments = null, string? workingDirectory = null) =>
                LaunchedExecutables.Add((executablePath, arguments, workingDirectory));
        }

        private sealed class FakeInstalledAppsInspector : IInstalledAppsInspector
        {
            private readonly IReadOnlyList<InstalledAppInfo> apps;
            public FakeInstalledAppsInspector(params InstalledAppInfo[] apps) { this.apps = apps; }
            public IReadOnlyList<InstalledAppInfo> ListInstalledApps() => apps;
        }

        private sealed class StubHttpHandler : HttpMessageHandler
        {
            private readonly Func<HttpRequestMessage, HttpResponseMessage> responder;
            public List<Uri> Requests { get; } = new List<Uri>();

            public StubHttpHandler(Func<HttpRequestMessage, HttpResponseMessage> responder)
            {
                this.responder = responder;
            }

            protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
            {
                cancellationToken.ThrowIfCancellationRequested();
                lock (Requests)
                {
                    if (request.RequestUri != null)
                        Requests.Add(request.RequestUri);
                }
                return Task.FromResult(responder(request));
            }
        }

        private sealed class FakeMusicSession : IMusicSession
        {
            public string Path { get; }
            public bool Played { get; private set; }
            public double Volume { get; private set; }
            public bool Disposed { get; private set; }

            public FakeMusicSession(string path) { Path = path; }
            public void Play() => Played = true;
            public void SetVolume(double volume) => Volume = volume;
            public void Dispose() { Disposed = true; Volume = 0; }
        }

        private sealed class FakeMusicBackend : IMusicBackend
        {
            public List<FakeMusicSession> Sessions { get; } = new List<FakeMusicSession>();

            public Task<IMusicSession> PrepareAsync(string path, CancellationToken token)
            {
                token.ThrowIfCancellationRequested();
                var session = new FakeMusicSession(path);
                Sessions.Add(session);
                return Task.FromResult<IMusicSession>(session);
            }
        }

        private sealed class FakeVideoSession : IVideoSession
        {
            public string Path { get; }
            public int Width => 1280;
            public int Height => 720;
            public bool Ended { get; set; }
            public double Volume { get; private set; }
            public bool Paused { get; private set; }
            public bool Disposed { get; private set; }

            public FakeVideoSession(string path) { Path = path; }
            public bool CopyFrame(byte[] destination, ref long version) { version++; return true; }
            public void SetVolume(double volume) => Volume = volume;
            public void SetPaused(bool paused) => Paused = paused;
            public void Dispose() { Disposed = true; Volume = 0; }
        }

        private sealed class FakeVideoBackend : IVideoBackend
        {
            public List<FakeVideoSession> Sessions { get; } = new List<FakeVideoSession>();

            public Task<IVideoSession> PrepareAsync(string path, CancellationToken token)
            {
                token.ThrowIfCancellationRequested();
                var session = new FakeVideoSession(path);
                Sessions.Add(session);
                return Task.FromResult<IVideoSession>(session);
            }
        }

        private sealed class FakeSdlController
        {
            public int InstanceId { get; }
            public IntPtr Handle { get; }
            public string Name { get; }
            public Dictionary<int, byte> Buttons { get; } = new Dictionary<int, byte>();
            public Dictionary<int, short> Axes { get; } = new Dictionary<int, short>();

            public FakeSdlController(int instanceId, IntPtr handle, string name)
            {
                InstanceId = instanceId;
                Handle = handle;
                Name = name;
            }
        }

        private sealed class FakeSdlNative : ISdlNative
        {
            private readonly List<FakeSdlController> devices = new List<FakeSdlController>();
            private readonly Dictionary<IntPtr, FakeSdlController> byHandle = new Dictionary<IntPtr, FakeSdlController>();
            private int nextId = 1;
            private long nextHandle = 0x2000;

            public FakeSdlController AddController(string name)
            {
                var ctrl = new FakeSdlController(nextId++, new IntPtr(nextHandle += 0x10), name);
                devices.Add(ctrl);
                byHandle[ctrl.Handle] = ctrl;
                return ctrl;
            }

            public bool InitGameController() => true;
            public void Quit() { }
            public void PumpAndReadEvents(out SdlDeviceEvent[] events) => events = Array.Empty<SdlDeviceEvent>();
            public int NumJoysticks() => devices.Count;
            public bool IsGameController(int deviceIndex) => deviceIndex >= 0 && deviceIndex < devices.Count;
            public IntPtr OpenController(int deviceIndex) => IsGameController(deviceIndex) ? devices[deviceIndex].Handle : IntPtr.Zero;
            public void CloseController(IntPtr controller) { }
            public int GetInstanceId(IntPtr controller) => byHandle.TryGetValue(controller, out var d) ? d.InstanceId : -1;
            public byte GetButton(IntPtr controller, int button) =>
                byHandle.TryGetValue(controller, out var d) && d.Buttons.TryGetValue(button, out var v) ? v : (byte)0;
            public short GetAxis(IntPtr controller, int axis) =>
                byHandle.TryGetValue(controller, out var d) && d.Axes.TryGetValue(axis, out var v) ? v : (short)0;
            public string? GetControllerName(IntPtr controller) => byHandle.TryGetValue(controller, out var d) ? d.Name : null;
        }

        private sealed class ShellInputBridge : IGamepadInputTarget
        {
            private readonly GamepadStateMachine stateMachine = new GamepadStateMachine();
            private readonly Func<DateTime> clock;

            public bool ExternalGamepadOwned { get; private set; }
            public int ClearCalls { get; private set; }
            public List<string> DispatchedActions { get; } = new List<string>();
            public event Action<string>? ActionDispatched;

            public ShellInputBridge(Func<DateTime> clock)
            {
                this.clock = clock;
                stateMachine.Action += action =>
                {
                    DispatchedActions.Add(action);
                    ActionDispatched?.Invoke(action);
                };
            }

            public void SetExternalGamepadOwned(bool owned) => ExternalGamepadOwned = owned;

            public void ReceiveGamepadButtons(ushort buttons)
            {
                stateMachine.Process(buttons, clock());
            }

            public void ClearController()
            {
                ClearCalls++;
                stateMachine.Reset();
            }
        }

        public sealed class ThrowingInitModule : IModule
        {
            public void Initialize() => throw new InvalidOperationException("模拟故障插件初始化异常");
            public IEnumerable<Contribution> GetSections() { yield break; }
            public void Dispose() { }
        }

        private static HttpResponseMessage JsonOk(string json)
        {
            return new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent(json, Encoding.UTF8, "application/json")
            };
        }

        private static GameSessionTrackerOptions DeterministicTrackerOptions()
        {
            return new GameSessionTrackerOptions
            {
                EnableBackgroundPolling = false,
                StartupGracePeriod = TimeSpan.FromSeconds(30),
                SteamExitSampleThreshold = 2,
                ProcessExitSampleThreshold = 3,
                ProcessExitGracePeriod = TimeSpan.FromSeconds(3)
            };
        }

        private static (string SteamRoot, string EpicDir, string XboxRoot, string LocalExePath, InstalledAppInfo XboxApp)
            CreateMultiPlatformFixtures(string workspace)
        {
            // 1. Steam 已安装游戏（1245620 - ELDEN RING）
            string steamRoot = Path.Combine(workspace, "Steam");
            string steamApps = Path.Combine(steamRoot, "steamapps");
            string eldenDir = Path.Combine(steamApps, "common", "ELDEN RING");
            string libraryCache = Path.Combine(steamRoot, "appcache", "librarycache");
            Directory.CreateDirectory(eldenDir);
            Directory.CreateDirectory(libraryCache);

            File.WriteAllText(Path.Combine(libraryCache, "1245620_library_600x900.jpg"), "fake-cover");
            File.WriteAllText(Path.Combine(libraryCache, "1245620_library_hero.jpg"), "fake-hero");

            string escapedSteamRoot = steamRoot.Replace("\\", "\\\\");
            File.WriteAllText(Path.Combine(steamApps, "libraryfolders.vdf"),
                "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"" + escapedSteamRoot + "\"\n\t}\n}\n",
                Encoding.UTF8);

            File.WriteAllText(Path.Combine(steamApps, "appmanifest_1245620.acf"),
                "\"AppState\"\n{\n" +
                "\t\"appid\"\t\t\"1245620\"\n" +
                "\t\"name\"\t\t\"ELDEN RING\"\n" +
                "\t\"installdir\"\t\"ELDEN RING\"\n" +
                "\t\"StateFlags\"\t\"4\"\n" +
                "}\n",
                Encoding.UTF8);

            // 2. Epic 免登录本地 *.item 清单（Hades）
            string epicDir = Path.Combine(workspace, "EpicManifests");
            string hadesDir = Path.Combine(workspace, "EpicGames", "Hades");
            Directory.CreateDirectory(epicDir);
            Directory.CreateDirectory(hadesDir);
            File.WriteAllText(Path.Combine(epicDir, "hades.item"),
                "{\n" +
                "  \"AppName\": \"Min\",\n" +
                "  \"DisplayName\": \"Hades\",\n" +
                "  \"InstallLocation\": \"" + hadesDir.Replace("\\", "\\\\") + "\",\n" +
                "  \"LaunchExecutable\": \"x64/Hades.exe\",\n" +
                "  \"CatalogNamespace\": \"ns-hades\",\n" +
                "  \"CatalogItemId\": \"item-hades\",\n" +
                "  \"bIsIncompleteInstall\": false,\n" +
                "  \"MainGameAppName\": \"Min\"\n" +
                "}\n",
                Encoding.UTF8);

            // 3. Xbox 免登录本地 MicrosoftGame.config + AppX 映射（Forza Horizon 5）
            string xboxRoot = Path.Combine(workspace, "XboxGames");
            string forzaContent = Path.Combine(xboxRoot, "ForzaHorizon5", "Content");
            Directory.CreateDirectory(forzaContent);
            File.WriteAllText(Path.Combine(forzaContent, "MicrosoftGame.config"),
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n" +
                "<Game configVersion=\"1\">\n" +
                "  <Identity Name=\"Microsoft.624F8B84B80\" Publisher=\"CN=Microsoft\" Version=\"1.0.0.0\" />\n" +
                "  <ExecutableList>\n" +
                "    <Executable Name=\"ForzaHorizon5.exe\" Id=\"Forzahorizon5\" TargetDeviceFamily=\"PC\" />\n" +
                "  </ExecutableList>\n" +
                "  <ShellVisuals DefaultDisplayName=\"Forza Horizon 5\" />\n" +
                "</Game>\n",
                Encoding.UTF8);

            var xboxApp = new InstalledAppInfo("Microsoft.624F8B84B80_8wekyb3d8bbwe", forzaContent, "Forza Horizon 5");

            // 4. 手动本地游戏（Celeste）
            string localDir = Path.Combine(workspace, "LocalGames", "Celeste");
            Directory.CreateDirectory(localDir);
            string localExe = Path.Combine(localDir, "Celeste.exe");
            File.WriteAllText(localExe, "fake-exe");

            return (steamRoot, epicDir, xboxRoot, localExe, xboxApp);
        }

        private static string CreatePluginsFixture(string workspace, bool includeBrokenPlugins)
        {
            string repo = FindRepoRoot();
            string pluginsRoot = Path.Combine(workspace, "plugins");
            Directory.CreateDirectory(pluginsRoot);

            string demoDir = Path.Combine(pluginsRoot, "Demo");
            Directory.CreateDirectory(demoDir);
            File.Copy(typeof(Demo.Module).Assembly.Location, Path.Combine(demoDir, "Demo.dll"));
            File.Copy(Path.Combine(repo, "plugins", "Demo", "plugin.json"), Path.Combine(demoDir, "plugin.json"));

            string assetsDir = Path.Combine(pluginsRoot, "LocalAssets");
            Directory.CreateDirectory(assetsDir);
            File.Copy(typeof(LocalAssets.Module).Assembly.Location, Path.Combine(assetsDir, "LocalAssets.dll"));
            File.Copy(Path.Combine(repo, "plugins", "LocalAssets", "plugin.json"), Path.Combine(assetsDir, "plugin.json"));

            if (includeBrokenPlugins)
            {
                string brokenJsonDir = Path.Combine(pluginsRoot, "BrokenManifest");
                Directory.CreateDirectory(brokenJsonDir);
                File.WriteAllText(Path.Combine(brokenJsonDir, "plugin.json"), "{ invalid json");

                string throwingDir = Path.Combine(pluginsRoot, "ThrowingPlugin");
                Directory.CreateDirectory(throwingDir);
                File.Copy(typeof(IntegrationTests).Assembly.Location, Path.Combine(throwingDir, "ThrowingFixture.dll"));
                File.WriteAllText(Path.Combine(throwingDir, "plugin.json"),
                    "{\"schema\":2,\"hostContract\":1,\"id\":\"test.throwing\",\"version\":\"1.0.0\",\"enabled\":true," +
                    "\"entry\":\"ThrowingFixture.dll\",\"type\":\"" + typeof(ThrowingInitModule).FullName + "\"," +
                    "\"capabilities\":[],\"dependencies\":[]}");
            }

            return pluginsRoot;
        }

        // =========================================================================
        // C4.4 主链路：多平台聚合 -> 预览 -> 手柄确认启动 -> 会话运行(静音/暂停手柄)
        // -> 嵌套启动器切换保持运行 -> 2次退出采样恢复大厅并持久化时长 -> Steam奖杯与缓存 -> 安全模式降级
        // =========================================================================

        [Fact]
        public async Task EndToEnd_FullStandalonePipeline_BrowsePreviewGamepadLaunchSessionPlaytimeTrophyAndSafeMode()
        {
            string temp = CreateTempDir("e2e-full");
            string userData = Path.Combine(temp, "userdata");
            Directory.CreateDirectory(userData);

            try
            {
                // 0. 启动参数与持久化配置准备
                var startup = StartupOptions.Parse(new[] { "--data", userData, "--windowed" });
                Assert.Equal(Path.GetFullPath(userData), startup.DataRoot);
                Assert.True(startup.Windowed);
                Assert.False(startup.SafeMode);

                var persistedSettings = new StandaloneSettings
                {
                    SteamApiKey = "INTEGRATION-KEY",
                    SteamId64 = "76561198000012345",
                    ScanSteam = true,
                    ScanEpic = true,
                    ScanXbox = true,
                    AutoSyncOwnedSteam = true,
                    EnableSdlGamepad = true
                };
                persistedSettings.Save(startup.DataRoot);
                var settings = StandaloneSettings.Load(startup.DataRoot);
                Assert.Null(settings.Diagnostic);
                Assert.Equal("INTEGRATION-KEY", settings.SteamApiKey);

                // 1. 多平台本地环境 + 手动本地游戏准备
                var (steamRoot, epicDir, xboxRoot, localExe, xboxApp) = CreateMultiPlatformFixtures(temp);
                string pluginsRoot = CreatePluginsFixture(temp, includeBrokenPlugins: true);

                var clock = new FakeClock(new DateTime(2026, 11, 27, 8, 0, 0, DateTimeKind.Utc));
                var registry = new FakeWindowsRegistry();
                registry.SetString(SteamScanner.SteamRegistrySubKey, SteamScanner.SteamPathValueName, steamRoot);
                registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 0);

                var processInspector = new FakeProcessInspector();
                var launcher = new FakeProcessLauncher();
                var installedApps = new FakeInstalledAppsInspector(xboxApp);

                bool networkOffline = false;
                var httpHandler = new StubHttpHandler(req =>
                {
                    if (networkOffline)
                        return new HttpResponseMessage(HttpStatusCode.ServiceUnavailable);

                    string url = req.RequestUri!.AbsoluteUri;
                    if (url.Contains("GetOwnedGames", StringComparison.OrdinalIgnoreCase))
                    {
                        return JsonOk(@"{
                            ""response"": {
                                ""game_count"": 2,
                                ""games"": [
                                    { ""appid"": 1245620, ""name"": ""ELDEN RING"", ""playtime_forever"": 2 },
                                    { ""appid"": 1091500, ""name"": ""Cyberpunk 2077"", ""playtime_forever"": 60 }
                                ]
                            }
                        }");
                    }
                    if (url.Contains("GetPlayerAchievements", StringComparison.OrdinalIgnoreCase))
                    {
                        return JsonOk(@"{
                            ""playerstats"": {
                                ""steamID"": ""76561198000012345"",
                                ""gameName"": ""ELDEN RING"",
                                ""success"": true,
                                ""achievements"": [
                                    { ""apiname"": ""ACH_ELDEN_LORD"", ""achieved"": 1, ""unlocktime"": 1700000100 },
                                    { ""apiname"": ""ACH_MALENIA"", ""achieved"": 1, ""unlocktime"": 1700000200 },
                                    { ""apiname"": ""ACH_FIRST_STEP"", ""achieved"": 1, ""unlocktime"": 1700000050 }
                                ]
                            }
                        }");
                    }
                    if (url.Contains("GetSchemaForGame", StringComparison.OrdinalIgnoreCase))
                    {
                        return JsonOk(@"{
                            ""game"": {
                                ""availableGameStats"": {
                                    ""achievements"": [
                                        { ""name"": ""ACH_ELDEN_LORD"", ""displayName"": ""艾尔登之王"", ""description"": ""抵达结局"", ""hidden"": 1, ""icon"": ""https://cdn/lord.jpg"", ""icongray"": ""https://cdn/lord_g.jpg"" },
                                        { ""name"": ""ACH_MALENIA"", ""displayName"": ""米凯拉的锋刃"", ""description"": ""击败玛莲妮亚"", ""hidden"": 0, ""icon"": ""https://cdn/malenia.jpg"", ""icongray"": ""https://cdn/malenia_g.jpg"" },
                                        { ""name"": ""ACH_FIRST_STEP"", ""displayName"": ""第一步"", ""description"": ""踏入宁姆格福"", ""hidden"": 0, ""icon"": ""https://cdn/step.jpg"", ""icongray"": ""https://cdn/step_g.jpg"" }
                                    ]
                                }
                            }
                        }");
                    }
                    if (url.Contains("GetGlobalAchievementPercentagesForApp", StringComparison.OrdinalIgnoreCase))
                    {
                        return JsonOk(@"{
                            ""achievementpercentages"": {
                                ""achievements"": [
                                    { ""name"": ""ACH_ELDEN_LORD"", ""percent"": 3.8 },
                                    { ""name"": ""ACH_MALENIA"", ""percent"": 15.2 },
                                    { ""name"": ""ACH_FIRST_STEP"", ""percent"": 88.5 }
                                ]
                            }
                        }");
                    }
                    return new HttpResponseMessage(HttpStatusCode.NotFound);
                });

                var catalogStore = new LocalCatalogStore(startup.DataRoot);
                catalogStore.AddManualGame(new ManualGameEntry
                {
                    Id = "celeste",
                    Title = "Celeste",
                    ExecutablePath = localExe,
                    WorkingDirectory = Path.GetDirectoryName(localExe),
                    Platform = "PC"
                });

                var steamScanner = new SteamScanner(registry);
                var epicScanner = new EpicScanner();
                var xboxScanner = new XboxScanner();

                using var tracker = new GameSessionTracker(registry, processInspector, () => clock.UtcNow, DeterministicTrackerOptions());
                using var gameSource = new StandaloneGameSource(
                    catalogStore: catalogStore,
                    processLauncher: launcher,
                    registry: registry,
                    processInspector: processInspector,
                    installedAppsInspector: installedApps,
                    steamScanner: steamScanner,
                    epicScanner: epicScanner,
                    xboxScanner: xboxScanner,
                    sessionTracker: tracker,
                    httpHandler: httpHandler,
                    options: new StandaloneGameSourceOptions
                    {
                        ScanSteam = settings.ScanSteam,
                        ScanEpic = settings.ScanEpic,
                        ScanXbox = settings.ScanXbox,
                        SteamRoot = steamRoot,
                        EpicManifestsDirectory = epicDir,
                        XboxScanRoots = new[] { xboxRoot },
                        SteamApiKey = settings.SteamApiKey,
                        SteamId64 = settings.SteamId64,
                        AutoSyncOwnedSteam = settings.AutoSyncOwnedSteam
                    },
                    clock: () => clock.UtcNow);

                using var trophyService = new SteamTrophyService(
                    () => (settings.SteamApiKey, settings.SteamId64),
                    startup.DataRoot,
                    httpHandler,
                    () => clock.UtcNow,
                    cacheTtl: TimeSpan.FromMinutes(10),
                    minRefreshInterval: TimeSpan.FromSeconds(10));

                // 2. 插件装载与故障隔离（完整注入 ModuleContext.TrophyProvider）
                using var moduleLoader = new ModuleLoader();
                await moduleLoader.LoadAsync(
                    pluginsRoot,
                    safe: startup.SafeMode,
                    CancellationToken.None,
                    timeoutMs: 2000,
                    context: new ModuleContext
                    {
                        UserDataRoot = startup.DataRoot,
                        TrophyProvider = trophyService
                    });

                Assert.Single(moduleLoader.Sections);
                Assert.NotNull(moduleLoader.GetCapability<IAssetProvider>());
                var loaderDiagnostics = moduleLoader.GetDiagnostics();
                Assert.Contains(loaderDiagnostics, d => d.StartsWith("demo.home：已启用", StringComparison.Ordinal));
                Assert.Contains(loaderDiagnostics, d => d.StartsWith("assets.local：已启用", StringComparison.Ordinal));
                Assert.Contains(loaderDiagnostics, d => d.StartsWith("BrokenManifest：", StringComparison.Ordinal));
                Assert.Contains(loaderDiagnostics, d => d.StartsWith("test.throwing：", StringComparison.Ordinal));

                // 3. 多平台游戏聚合浏览 + 远端已购 Steam 同步
                var initialCatalog = gameSource.Read();
                Assert.Equal(4, initialCatalog.Count);
                Assert.Contains(initialCatalog, g => g.Provider == "steam" && g.ItemId == "1245620" && g.IsInstalled);
                Assert.Contains(initialCatalog, g => g.Provider == "epic" && g.ItemId == "Min" && g.IsInstalled);
                Assert.Contains(initialCatalog, g => g.Provider == "xbox" && g.Title == "Forza Horizon 5" && g.IsInstalled);
                Assert.Contains(initialCatalog, g => g.Provider == "local" && g.ItemId == "celeste" && g.IsInstalled);

                int libraryChangedCount = 0;
                gameSource.LibraryChanged += () => libraryChangedCount++;
                await gameSource.RefreshAsync(CancellationToken.None);
                Assert.Null(gameSource.LastRefreshError);
                Assert.True(libraryChangedCount >= 1);

                var catalog = gameSource.Read();
                Assert.Equal(5, catalog.Count); // 4 已安装 + 1 远端未安装 Cyberpunk 2077
                Assert.Contains(catalog, g => g.Provider == "steam" && g.ItemId == "1091500" && !g.IsInstalled && g.CanInstall == true);

                // 4. 组装 MediaPreview + SDL2 手柄协调器 + 会话联动（模拟 StandaloneWindow 与 ShellControl 协同）
                var musicBackend = new FakeMusicBackend();
                var videoBackend = new FakeVideoBackend();
                using var mediaPreview = new MediaPreview();
                IVideoSession? presentedVideo = null;

                var fakeSdl = new FakeSdlNative();
                var dualSense = fakeSdl.AddController("DualSense Wireless Controller");
                var gamepadManager = new SdlGamepadManager(fakeSdl);
                var inputBridge = new ShellInputBridge(() => clock.UtcNow);
                using var gamepadCoordinator = new GamepadPollCoordinator(gamepadManager, inputBridge, settings.EnableSdlGamepad);
                gamepadCoordinator.SetWindowActive(true);

                Assert.True(gamepadCoordinator.IsSdlActive);
                Assert.True(inputBridge.ExternalGamepadOwned);
                Assert.True(gamepadCoordinator.CanPoll);

                int selectedIndex = 0;
                int eldenIndex = catalog.ToList().FindIndex(g => g.Provider == "steam" && g.ItemId == "1245620");
                Assert.True(eldenIndex >= 0);

                var sessionTimeline = new List<GameSessionState>();
                gameSource.SessionChanged += state =>
                {
                    sessionTimeline.Add(state);
                    gamepadCoordinator.SetGameSessionBusy(state.Busy);
                    if (state.Busy)
                    {
                        mediaPreview.Cancel();
                    }
                };

                inputBridge.ActionDispatched += action =>
                {
                    if (action == "right")
                        selectedIndex = (selectedIndex + 1) % catalog.Count;
                    else if (action == "left")
                        selectedIndex = (selectedIndex - 1 + catalog.Count) % catalog.Count;
                    else if (action == "accept")
                        gameSource.Start(catalog[selectedIndex]);
                };

                // 用手柄导航选中 ELDEN RING
                for (int step = 0; step < eldenIndex; step++)
                {
                    dualSense.Buttons[SdlButtonMap.ButtonDPadRight] = 1;
                    clock.AdvanceSeconds(0.1);
                    gamepadCoordinator.Tick(clock.UtcNow);
                    dualSense.Buttons[SdlButtonMap.ButtonDPadRight] = 0;
                    clock.AdvanceSeconds(0.1);
                    gamepadCoordinator.Tick(clock.UtcNow);
                }
                Assert.Equal("1245620", catalog[selectedIndex].ItemId);

                // 5. 选中游戏触发背景音乐与预告视频预览
                var previewRequest = new PreviewRequest
                {
                    MusicPath = Path.Combine(temp, "elden-theme.mp3"),
                    VideoPath = Path.Combine(temp, "elden-trailer.mp4"),
                    MusicVolume = 0.4,
                    VideoVolume = 0.6,
                    TrailerAudio = false,
                    AutoVideo = true
                };
                await mediaPreview.SelectAsync(
                    musicBackend,
                    videoBackend,
                    previewRequest,
                    video => presentedVideo = video,
                    musicDwell: 0,
                    videoDwell: 10);
                await WaitUntilAsync(
                    () => musicBackend.Sessions.Count >= 1 && musicBackend.Sessions[0].Played && mediaPreview.ActiveMusicPath != null,
                    TimeSpan.FromSeconds(2));

                Assert.Single(musicBackend.Sessions);
                Assert.True(musicBackend.Sessions[0].Played);
                Assert.False(musicBackend.Sessions[0].Disposed);
                Assert.Equal(previewRequest.MusicPath, mediaPreview.ActiveMusicPath);
                Assert.Single(videoBackend.Sessions);
                Assert.Same(videoBackend.Sessions[0], presentedVideo);
                Assert.False(videoBackend.Sessions[0].Disposed);

                // 6. 手柄按下确认启动 Steam 游戏 -> 触发预览静音/释放与手柄暂停
                dualSense.Buttons[SdlButtonMap.ButtonA] = 1;
                clock.AdvanceSeconds(0.1);
                gamepadCoordinator.Tick(clock.UtcNow);
                dualSense.Buttons[SdlButtonMap.ButtonA] = 0;

                Assert.Single(launcher.LaunchedUris);
                Assert.Equal("steam://rungameid/1245620", launcher.LaunchedUris[0]);
                Assert.Single(sessionTimeline);
                Assert.Equal("启动中", sessionTimeline[0].State);
                Assert.True(sessionTimeline[0].Busy);

                // 验证预览已静音释放且手柄轮询已暂停
                Assert.True(musicBackend.Sessions[0].Disposed);
                Assert.Equal(0, musicBackend.Sessions[0].Volume);
                Assert.True(videoBackend.Sessions[0].Disposed);
                Assert.Null(presentedVideo);
                Assert.Null(mediaPreview.ActiveMusicPath);
                Assert.False(gamepadCoordinator.CanPoll);

                // 游戏启动/运行期间继续按手柄不得误触发导航或二次启动
                int actionsBeforeBusy = inputBridge.DispatchedActions.Count;
                dualSense.Buttons[SdlButtonMap.ButtonDPadRight] = 1;
                clock.AdvanceSeconds(0.5);
                gamepadCoordinator.Tick(clock.UtcNow);
                dualSense.Buttons[SdlButtonMap.ButtonDPadRight] = 0;
                Assert.Equal(actionsBeforeBusy, inputBridge.DispatchedActions.Count);
                Assert.Single(launcher.LaunchedUris);

                // 7. 会话进入运行态（RunningAppID = 1245620）
                clock.AdvanceSeconds(2);
                registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 1245620);
                tracker.PollOnce();
                Assert.Equal(2, sessionTimeline.Count);
                Assert.Equal("运行中", sessionTimeline[1].State);
                Assert.True(sessionTimeline[1].Busy);

                // 8. 模拟嵌套启动器切换：RunningAppID 短暂归零但 Apps/<appid>/Running 保持为 1
                clock.AdvanceSeconds(20);
                registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 0);
                registry.SetInt(GameSessionTracker.SteamAppsRegistryPrefix + "1245620", GameSessionTracker.AppRunningValueName, 1);
                tracker.PollOnce();
                Assert.Equal(2, sessionTimeline.Count);
                Assert.True(tracker.IsTracking);

                // 单次瞬时抖动（两者都为 0 仅 1 次采样）不得误判退出
                clock.AdvanceSeconds(10);
                registry.SetInt(GameSessionTracker.SteamAppsRegistryPrefix + "1245620", GameSessionTracker.AppRunningValueName, 0);
                tracker.PollOnce();
                Assert.Equal(2, sessionTimeline.Count);
                Assert.True(tracker.IsTracking);

                // 主进程接管后恢复 RunningAppID，重置连续未命中计数
                clock.AdvanceSeconds(30);
                registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 1245620);
                tracker.PollOnce();
                Assert.Equal(2, sessionTimeline.Count);
                Assert.True(tracker.IsTracking);

                // 9. 游戏退出：连续 2 次采样未运行后恢复大厅并持久化游玩时长
                registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 0);
                registry.SetInt(GameSessionTracker.SteamAppsRegistryPrefix + "1245620", GameSessionTracker.AppRunningValueName, 0);

                // 第 1 次退出采样：仍在防抖窗口内
                clock.AdvanceSeconds(1);
                tracker.PollOnce();
                Assert.Equal(2, sessionTimeline.Count);
                Assert.True(tracker.IsTracking);
                Assert.False(gamepadCoordinator.CanPoll);

                // 第 2 次退出采样：确认退出、结算游玩时长并恢复大厅
                clock.AdvanceSeconds(1);
                tracker.PollOnce();
                Assert.Equal(3, sessionTimeline.Count);
                Assert.Equal("已退出", sessionTimeline[2].State);
                Assert.False(sessionTimeline[2].Busy);
                Assert.False(tracker.IsTracking);
                Assert.True(gamepadCoordinator.CanPoll);

                // 验证游玩时长已持久化到 catalog.json（原 Steam 远端 2 分钟 = 120s + 本次会话 62s = 182s）
                var reloadedStore = new LocalCatalogStore(startup.DataRoot);
                var reloadedSnapshot = reloadedStore.Load();
                string eldenKey = LocalCatalogStore.BuildKey("steam", "local", "1245620");
                Assert.True(reloadedSnapshot.Overrides.TryGetValue(eldenKey, out var eldenOverride));
                Assert.Equal(182UL, eldenOverride.PlaytimeSeconds);
                Assert.Equal(clock.UtcNow, eldenOverride.LastActivityUtc);

                // 验证内存快照也已更新且恢复大厅后预览与手柄恢复正常
                var afterExitCatalog = gameSource.Read();
                var updatedElden = afterExitCatalog.Single(g => g.Provider == "steam" && g.ItemId == "1245620");
                Assert.Equal(182UL, updatedElden.Playtime);
                Assert.Same(afterExitCatalog[0], updatedElden); // 最近游玩排到首位

                await mediaPreview.SelectAsync(
                    musicBackend,
                    videoBackend,
                    previewRequest,
                    video => presentedVideo = video,
                    musicDwell: 0,
                    videoDwell: 10);
                await WaitUntilAsync(
                    () => musicBackend.Sessions.Count >= 2 && musicBackend.Sessions[1].Played,
                    TimeSpan.FromSeconds(2));
                Assert.Equal(2, musicBackend.Sessions.Count);
                Assert.False(musicBackend.Sessions[1].Disposed);
                Assert.NotNull(presentedVideo);

                // 10. 读取 Steam 奖杯摘要（全解锁白金 + 稀有度分级）并验证本地缓存与断网回退
                Assert.True(trophyService.CanProvide(updatedElden));
                Assert.False(trophyService.CanProvide(afterExitCatalog.Single(g => g.Provider == "epic")));
                Assert.False(trophyService.CanProvide(afterExitCatalog.Single(g => g.Provider == "xbox")));
                Assert.False(trophyService.CanProvide(afterExitCatalog.Single(g => g.Provider == "local")));

                var trophies = await trophyService.GetTrophiesAsync(updatedElden, forceRefresh: false, CancellationToken.None);
                Assert.True(trophies.Available);
                Assert.True(trophies.Platinum);
                Assert.Equal(3, trophies.Total);
                Assert.Equal(3, trophies.Unlocked);
                Assert.Equal(1, trophies.Gold);   // 3.8% <= 5%
                Assert.Equal(1, trophies.Silver); // 15.2% <= 20%
                Assert.Equal(1, trophies.Bronze); // 88.5%
                Assert.True(File.Exists(trophyService.GetCachePath(1245620)));

                // 模拟断网且缓存超过 TTL -> 自动回退本地缓存不抛异常
                networkOffline = true;
                clock.Advance(TimeSpan.FromMinutes(30));
                var cachedTrophies = await trophyService.GetTrophiesAsync(updatedElden, forceRefresh: false, CancellationToken.None);
                Assert.True(cachedTrophies.Available);
                Assert.True(cachedTrophies.Platinum);
                Assert.Equal(3, cachedTrophies.Unlocked);
                Assert.False(string.IsNullOrWhiteSpace(trophyService.LastDiagnostic));

                // 11. 切换到安全模式（--safe）：跳过全部插件，但游戏库读取（含已持久化的游玩时长）与启动完全正常
                var safeStartup = StartupOptions.Parse(new[] { "--data", userData, "--safe" });
                Assert.True(safeStartup.SafeMode);

                using var safeLoader = new ModuleLoader();
                await safeLoader.LoadAsync(
                    pluginsRoot,
                    safe: safeStartup.SafeMode,
                    CancellationToken.None,
                    timeoutMs: 2000,
                    context: new ModuleContext { UserDataRoot = safeStartup.DataRoot, TrophyProvider = trophyService });
                Assert.Empty(safeLoader.Sections);
                Assert.Null(safeLoader.GetCapability<IAssetProvider>());
                Assert.Empty(safeLoader.GetDiagnostics());

                var safeLauncher = new FakeProcessLauncher();
                using var safeTracker = new GameSessionTracker(registry, processInspector, () => clock.UtcNow, DeterministicTrackerOptions());
                using var safeSource = new StandaloneGameSource(
                    catalogStore: new LocalCatalogStore(safeStartup.DataRoot),
                    processLauncher: safeLauncher,
                    registry: registry,
                    processInspector: processInspector,
                    installedAppsInspector: installedApps,
                    steamScanner: new SteamScanner(registry),
                    epicScanner: new EpicScanner(),
                    xboxScanner: new XboxScanner(),
                    sessionTracker: safeTracker,
                    options: new StandaloneGameSourceOptions
                    {
                        ScanSteam = true,
                        ScanEpic = true,
                        ScanXbox = true,
                        SteamRoot = steamRoot,
                        EpicManifestsDirectory = epicDir,
                        XboxScanRoots = new[] { xboxRoot }
                    },
                    clock: () => clock.UtcNow);

                var safeItems = safeSource.Read();
                Assert.Equal(5, safeItems.Count);
                var safeElden = safeItems.Single(g => g.Provider == "steam" && g.ItemId == "1245620");
                Assert.Equal(182UL, safeElden.Playtime);
                safeSource.Start(safeElden);
                Assert.Single(safeLauncher.LaunchedUris);
                Assert.Equal("steam://rungameid/1245620", safeLauncher.LaunchedUris[0]);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        // =========================================================================
        // 非 Steam（Epic/本地）进程追踪：套娃启动器切换防抖、游玩时长结算与预览静音联动
        // =========================================================================

        [Fact]
        public async Task EndToEnd_NonSteamProcessTracking_SurvivesLauncherHandoffAndSettlesPlaytime()
        {
            string temp = CreateTempDir("e2e-nonsteam");
            string userData = Path.Combine(temp, "userdata");
            Directory.CreateDirectory(userData);

            try
            {
                var (steamRoot, epicDir, xboxRoot, localExe, xboxApp) = CreateMultiPlatformFixtures(temp);
                var clock = new FakeClock(new DateTime(2026, 11, 27, 10, 0, 0, DateTimeKind.Utc));
                var processInspector = new FakeProcessInspector
                {
                    Processes = new List<ProcessEntry>
                    {
                        new ProcessEntry(100, "explorer.exe", @"C:\Windows\explorer.exe")
                    }
                };
                var launcher = new FakeProcessLauncher();
                var catalogStore = new LocalCatalogStore(userData);

                using var tracker = new GameSessionTracker(null, processInspector, () => clock.UtcNow, DeterministicTrackerOptions());
                using var source = new StandaloneGameSource(
                    catalogStore: catalogStore,
                    processLauncher: launcher,
                    processInspector: processInspector,
                    installedAppsInspector: new FakeInstalledAppsInspector(xboxApp),
                    sessionTracker: tracker,
                    options: new StandaloneGameSourceOptions
                    {
                        ScanSteam = false,
                        ScanEpic = true,
                        ScanXbox = false,
                        EpicManifestsDirectory = epicDir
                    },
                    clock: () => clock.UtcNow);

                var musicBackend = new FakeMusicBackend();
                using var preview = new MediaPreview();
                var epicGame = Assert.Single(source.Read());
                Assert.Equal("epic", epicGame.Provider);
                Assert.Equal("Hades", epicGame.Title);

                // 先启动大厅背景音乐
                await preview.SelectAsync(
                    musicBackend,
                    null,
                    new PreviewRequest { MusicPath = Path.Combine(temp, "hades-bgm.mp3"), AutoVideo = false },
                    _ => { },
                    musicDwell: 5,
                    videoDwell: 5);
                Assert.Single(musicBackend.Sessions);
                Assert.False(musicBackend.Sessions[0].Disposed);

                var states = new List<GameSessionState>();
                source.SessionChanged += state =>
                {
                    states.Add(state);
                    if (state.Busy)
                        preview.Cancel();
                };

                // 启动 Epic 游戏 -> 静音释放预览
                source.Start(epicGame);
                Assert.Single(launcher.LaunchedUris);
                Assert.StartsWith("com.epicgames.launcher://apps/", launcher.LaunchedUris[0], StringComparison.Ordinal);
                Assert.True(musicBackend.Sessions[0].Disposed);

                // 1. 先出现启动器子进程（位于安装目录内）-> 进入运行态
                string launcherExeInDir = Path.Combine(epicGame.InstallDirectory!, "Launcher.exe");
                string realGameExeInDir = Path.Combine(epicGame.InstallDirectory!, "x64", "Hades.exe");
                clock.AdvanceSeconds(1);
                processInspector.Processes = new List<ProcessEntry>
                {
                    new ProcessEntry(100, "explorer.exe", @"C:\Windows\explorer.exe"),
                    new ProcessEntry(501, "Launcher.exe", launcherExeInDir)
                };
                tracker.PollOnce();
                Assert.Equal("运行中", states.Last().State);

                // 2. 启动器退出后短暂 2 秒真空期拉起真正游戏进程 -> 防抖不误判退出
                clock.AdvanceSeconds(10);
                processInspector.Processes = new List<ProcessEntry>
                {
                    new ProcessEntry(100, "explorer.exe", @"C:\Windows\explorer.exe")
                };
                tracker.PollOnce(); // miss 1
                clock.AdvanceSeconds(1);
                tracker.PollOnce(); // miss 2
                Assert.True(tracker.IsTracking);
                Assert.Equal(2, states.Count);

                // 真正游戏进程出现 -> 重置 miss 计数继续运行
                clock.AdvanceSeconds(1);
                processInspector.Processes = new List<ProcessEntry>
                {
                    new ProcessEntry(100, "explorer.exe", @"C:\Windows\explorer.exe"),
                    new ProcessEntry(502, "Hades.exe", realGameExeInDir)
                };
                tracker.PollOnce();
                Assert.True(tracker.IsTracking);

                // 3. 游玩后真正退出：连续 3 次采样且满足 3 秒宽限期后结算时长
                clock.AdvanceSeconds(45);
                processInspector.Processes = new List<ProcessEntry>
                {
                    new ProcessEntry(100, "explorer.exe", @"C:\Windows\explorer.exe")
                };
                tracker.PollOnce(); // T+0s miss 1
                clock.AdvanceSeconds(1.5);
                tracker.PollOnce(); // T+1.5s miss 2
                Assert.True(tracker.IsTracking);
                clock.AdvanceSeconds(2.0);
                tracker.PollOnce(); // T+3.5s miss 3 -> 确认退出
                Assert.False(tracker.IsTracking);
                Assert.Equal("已退出", states.Last().State);
                Assert.False(states.Last().Busy);

                var persisted = new LocalCatalogStore(userData).Load();
                string epicKey = LocalCatalogStore.BuildKey("epic", "local", "Min");
                Assert.True(persisted.Overrides.TryGetValue(epicKey, out var ov));
                Assert.True(ov.PlaytimeSeconds >= 60UL);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        // =========================================================================
        // SDL2 缺失时的 XInput 无缝回退 + 离线奖杯缓存协同验证
        // =========================================================================

        [Fact]
        public async Task EndToEnd_WhenSdlUnavailable_FallsBackToXInputWithoutBlockingLibraryOrTrophyCache()
        {
            string temp = CreateTempDir("e2e-xinput-fallback");
            string userData = Path.Combine(temp, "userdata");
            Directory.CreateDirectory(userData);

            try
            {
                var clock = new FakeClock(new DateTime(2026, 11, 27, 14, 0, 0, DateTimeKind.Utc));
                var manager = new SdlGamepadManager(native: null);
                var target = new ShellInputBridge(() => clock.UtcNow);
                using var coordinator = new GamepadPollCoordinator(manager, target, enableSdlGamepad: true);

                // SDL2 不可用时自动放权给内置 XInput
                Assert.False(coordinator.IsSdlActive);
                Assert.True(coordinator.IsXInputFallback);
                Assert.False(target.ExternalGamepadOwned);
                Assert.False(coordinator.CanPoll);

                coordinator.SetWindowActive(true);
                coordinator.Tick(clock.UtcNow);
                Assert.Empty(target.DispatchedActions);

                // 即使无网络凭据，预置奖杯缓存仍可正常供奖杯服务读取
                using var trophyService = new SteamTrophyService(() => ("", ""), userData, utcNow: () => clock.UtcNow);
                string cachePath = trophyService.GetCachePath(620);
                Directory.CreateDirectory(Path.GetDirectoryName(cachePath)!);
                File.WriteAllText(cachePath, @"{
                    ""schema"": 1,
                    ""appId"": 620,
                    ""fetchedAtUtc"": ""2026-11-27T13:55:00Z"",
                    ""data"": {
                        ""gameKey"": ""620"",
                        ""available"": true,
                        ""platinum"": false,
                        ""unlocked"": 12,
                        ""total"": 51,
                        ""gold"": 1,
                        ""silver"": 4,
                        ""bronze"": 7,
                        ""items"": []
                    }
                }", Encoding.UTF8);

                var portal2 = new GameItem { Provider = "steam", SourceInstance = "local", ItemId = "620", SourceId = "620", Platform = "Steam", Title = "Portal 2" };
                Assert.True(trophyService.CanProvide(portal2));
                var data = await trophyService.GetTrophiesAsync(portal2, forceRefresh: false, CancellationToken.None);
                Assert.True(data.Available);
                Assert.Equal(12, data.Unlocked);
                Assert.Equal(51, data.Total);
            }
            finally
            {
                TryDelete(temp);
            }
        }
    }
}
