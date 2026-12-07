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
    public sealed class SessionAndSourceTests
    {
        private static string CreateTempDir(string prefix)
        {
            string path = Path.Combine(Path.GetTempPath(), "modular-shell-tests", prefix + "-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(path);
            return path;
        }

        private static void TryDelete(string path)
        {
            try { if (Directory.Exists(path)) Directory.Delete(path, true); } catch { }
        }

        private sealed class FakeClock
        {
            public DateTime UtcNow { get; set; }
            public FakeClock(DateTime initialUtc) { UtcNow = initialUtc; }
            public void AdvanceSeconds(double seconds) { UtcNow = UtcNow.AddSeconds(seconds); }
        }

        private sealed class FakeWindowsRegistry : IWindowsRegistry
        {
            private readonly Dictionary<string, string> strings = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            private readonly Dictionary<string, int> ints = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);

            public void SetString(string subKey, string valueName, string value) => strings[$"{subKey}|{valueName}"] = value;
            public void SetInt(string subKey, string valueName, int value) => ints[$"{subKey}|{valueName}"] = value;

            public string GetCurrentUserString(string subKey, string valueName) =>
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
            public List<(string Executable, string Arguments, string WorkingDirectory)> LaunchedExecutables { get; } =
                new List<(string, string, string)>();

            public void LaunchUri(string uri) => LaunchedUris.Add(uri);

            public void LaunchExecutable(string executablePath, string arguments = null, string workingDirectory = null) =>
                LaunchedExecutables.Add((executablePath, arguments, workingDirectory));
        }

        private sealed class FakeInstalledAppsInspector : IInstalledAppsInspector
        {
            private readonly IReadOnlyList<InstalledAppInfo> apps;
            public FakeInstalledAppsInspector(params InstalledAppInfo[] apps) { this.apps = apps; }
            public IReadOnlyList<InstalledAppInfo> ListInstalledApps() => apps;
        }

        private sealed class FakeHttpMessageHandler : HttpMessageHandler
        {
            private readonly Func<HttpRequestMessage, HttpResponseMessage> responder;
            public int CallCount { get; private set; }

            public FakeHttpMessageHandler(Func<HttpRequestMessage, HttpResponseMessage> responder)
            {
                this.responder = responder;
            }

            protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
            {
                CallCount++;
                return Task.FromResult(responder(request));
            }
        }

        private static GameSessionTrackerOptions DeterministicOptions()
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

        // =========================================================================
        // C2.5: Steam 会话追踪器完整状态机与启动超时取消
        // =========================================================================

        [Fact]
        public void SteamSessionTracker_FullLifecycle_WaitsStartTracksRunningDebouncesExitAndRecordsDuration()
        {
            var clock = new FakeClock(new DateTime(2026, 5, 1, 10, 0, 0, DateTimeKind.Utc));
            var registry = new FakeWindowsRegistry();
            registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 0);

            using var tracker = new GameSessionTracker(registry, null, () => clock.UtcNow, DeterministicOptions());

            var events = new List<GameSessionState>();
            var completions = new List<(GameItem Item, ulong Seconds, DateTime EndedUtc)>();
            tracker.SessionChanged += s => events.Add(s);
            tracker.SessionCompleted += (item, sec, end) => completions.Add((item, sec, end));

            var steamGame = new GameItem
            {
                Provider = "steam",
                SourceInstance = "local",
                ItemId = "1245620",
                Title = "ELDEN RING",
                IsInstalled = true
            };

            // 1. 拉起游戏：立即进入“启动中”
            tracker.StartTracking(steamGame);
            Assert.True(tracker.IsTracking);
            Assert.Single(events);
            Assert.Equal("启动中", events[0].State);
            Assert.True(events[0].Busy);

            // 2. 启动等待 3 秒，RunningAppID 仍为 0，保持启动中不误判退出
            for (int i = 0; i < 3; i++)
            {
                clock.AdvanceSeconds(1);
                tracker.PollOnce();
            }
            Assert.Single(events);
            Assert.True(tracker.IsTracking);

            // 3. 第 4 秒进入运行态（RunningAppID == 1245620）
            clock.AdvanceSeconds(1); // T+4s
            registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 1245620);
            tracker.PollOnce();
            Assert.Equal(2, events.Count);
            Assert.Equal("运行中", events[1].State);
            Assert.True(events[1].Busy);

            // 4. 游玩 10 秒，期间子启动器切换但 RunningAppID 保持不变（或 Apps/<id>/Running == 1）
            clock.AdvanceSeconds(5); // T+9s
            tracker.PollOnce();
            Assert.Equal(2, events.Count);

            // 模拟 RunningAppID 瞬断但 Apps/1245620/Running 仍为 1
            clock.AdvanceSeconds(5); // T+14s
            registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 0);
            registry.SetInt(GameSessionTracker.SteamAppsRegistryPrefix + "1245620", GameSessionTracker.AppRunningValueName, 1);
            tracker.PollOnce();
            Assert.Equal(2, events.Count);
            Assert.True(tracker.IsTracking);

            // 5. RunningAppID 归零且 Apps/Running=0：第 1 次采样不退出（防抖）
            clock.AdvanceSeconds(1); // T+15s
            registry.SetInt(GameSessionTracker.SteamAppsRegistryPrefix + "1245620", GameSessionTracker.AppRunningValueName, 0);
            tracker.PollOnce();
            Assert.Equal(2, events.Count);
            Assert.True(tracker.IsTracking);
            Assert.Empty(completions);

            // 6. 连续第 2 次采样仍未运行 -> 真正退出并结算时长（T+16s - T+4s = 12s）
            clock.AdvanceSeconds(1); // T+16s
            tracker.PollOnce();
            Assert.False(tracker.IsTracking);
            Assert.Equal(3, events.Count);
            Assert.Equal("已退出", events[2].State);
            Assert.False(events[2].Busy);

            var completion = Assert.Single(completions);
            Assert.Equal("1245620", completion.Item.ItemId);
            Assert.Equal(12UL, completion.Seconds);
            Assert.Equal(new DateTime(2026, 5, 1, 10, 0, 16, DateTimeKind.Utc), completion.EndedUtc);
        }

        [Fact]
        public void SteamSessionTracker_StartupTimeout_EndsWithoutRecordingPlaytime()
        {
            var clock = new FakeClock(new DateTime(2026, 5, 1, 11, 0, 0, DateTimeKind.Utc));
            var registry = new FakeWindowsRegistry();
            registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 0);

            using var tracker = new GameSessionTracker(registry, null, () => clock.UtcNow, DeterministicOptions());

            var events = new List<GameSessionState>();
            int completionCount = 0;
            tracker.SessionChanged += s => events.Add(s);
            tracker.SessionCompleted += (_, _, _) => completionCount++;

            var steamGame = new GameItem { Provider = "steam", SourceInstance = "local", ItemId = "620", Title = "Portal 2" };
            tracker.StartTracking(steamGame);

            // 第 29 秒仍在宽限期内
            clock.AdvanceSeconds(29);
            tracker.PollOnce();
            Assert.True(tracker.IsTracking);
            Assert.Single(events);

            // 满 30 秒超时取消 -> 恢复非忙状态，不结算时长
            clock.AdvanceSeconds(1);
            tracker.PollOnce();
            Assert.False(tracker.IsTracking);
            Assert.Equal(2, events.Count);
            Assert.Equal("已结束", events[1].State);
            Assert.False(events[1].Busy);
            Assert.Equal("启动已取消或未检测到游戏运行", events[1].Message);
            Assert.Equal(0, completionCount);
        }

        // =========================================================================
        // C2.6: Epic / 本地进程追踪器（防套娃启动器空窗抖动）
        // =========================================================================

        [Fact]
        public void ProcessSessionTracker_IgnoresOneSecondGapDuringLauncherHandoff_AndExitsAfterThreeSeconds()
        {
            var clock = new FakeClock(new DateTime(2026, 5, 1, 12, 0, 0, DateTimeKind.Utc));
            var processes = new FakeProcessInspector();
            // 启动前已有无关进程与同名旧进程（验证新进程匹配不受旧基线干扰）
            processes.Processes.Add(new ProcessEntry(100, "explorer", @"C:\Windows\explorer.exe"));

            using var tracker = new GameSessionTracker(null, processes, () => clock.UtcNow, DeterministicOptions());

            var events = new List<GameSessionState>();
            var completions = new List<(GameItem Item, ulong Seconds, DateTime EndedUtc)>();
            tracker.SessionChanged += s => events.Add(s);
            tracker.SessionCompleted += (item, sec, end) => completions.Add((item, sec, end));

            var epicGame = new GameItem
            {
                Provider = "epic",
                SourceInstance = "local",
                ItemId = "Sugar",
                Title = "Alan Wake 2",
                InstallDirectory = @"D:\EpicGames\AlanWake2"
            };

            tracker.StartTracking(epicGame, "AlanWake2Launcher.exe");
            Assert.Single(events);
            Assert.Equal("启动中", events[0].State);
            Assert.True(events[0].Busy);

            // T+2s：套娃启动器出现（进程名不含 .exe，大小写不敏感匹配）
            clock.AdvanceSeconds(2);
            processes.Processes.Add(new ProcessEntry(501, "alanwake2launcher", @"D:\EpicGames\AlanWake2\AlanWake2Launcher.exe"));
            tracker.PollOnce();
            Assert.Equal(2, events.Count);
            Assert.Equal("运行中", events[1].State);
            Assert.True(events[1].Busy);

            // T+5s：启动器退出，出现 1 秒进程空窗（切主程序瞬间）-> 不得误判退出
            clock.AdvanceSeconds(3); // T+5s
            processes.Processes.RemoveAll(p => p.Id == 501);
            tracker.PollOnce();
            Assert.True(tracker.IsTracking);
            Assert.Equal(2, events.Count);

            // T+6s：主程序在安装目录子路径启动 -> 重置未命中计数，会话持续
            clock.AdvanceSeconds(1); // T+6s
            processes.Processes.Add(new ProcessEntry(502, "AlanWake2-Win64-Shipping", @"D:\EpicGames\AlanWake2\Binaries\Win64\AlanWake2-Win64-Shipping.exe"));
            tracker.PollOnce();
            Assert.True(tracker.IsTracking);
            Assert.Equal(2, events.Count);

            // 游玩至 T+16s
            clock.AdvanceSeconds(10); // T+16s
            tracker.PollOnce();
            Assert.True(tracker.IsTracking);

            // 主程序退出：连续 1s、2s 仍保持运行，连续 3s（3 次采样）后才真正退出
            processes.Processes.RemoveAll(p => p.Id == 502);

            clock.AdvanceSeconds(1); // T+17s (miss 1)
            tracker.PollOnce();
            Assert.True(tracker.IsTracking);
            Assert.Equal(2, events.Count);

            clock.AdvanceSeconds(1); // T+18s (miss 2)
            tracker.PollOnce();
            Assert.True(tracker.IsTracking);
            Assert.Equal(2, events.Count);

            clock.AdvanceSeconds(1); // T+19s (miss 3, 3s elapsed since T+16s)
            tracker.PollOnce();
            Assert.False(tracker.IsTracking);
            Assert.Equal(3, events.Count);
            Assert.Equal("已退出", events[2].State);
            Assert.False(events[2].Busy);

            var completion = Assert.Single(completions);
            Assert.Equal("Sugar", completion.Item.ItemId);
            Assert.Equal(17UL, completion.Seconds); // T+19s - T+2s = 17s
            Assert.Equal(new DateTime(2026, 5, 1, 12, 0, 19, DateTimeKind.Utc), completion.EndedUtc);
        }

        [Fact]
        public void ProcessSessionTracker_ExpectedExecutableName_IgnoresBaselineAndMatchesNewProcessOnly()
        {
            var clock = new FakeClock(new DateTime(2026, 5, 1, 12, 30, 0, DateTimeKind.Utc));
            var processes = new FakeProcessInspector();
            // 基线里已有一个同名的旧进程
            processes.Processes.Add(new ProcessEntry(200, "Hades", null));

            using var tracker = new GameSessionTracker(null, processes, () => clock.UtcNow, DeterministicOptions());
            var events = new List<GameSessionState>();
            tracker.SessionChanged += s => events.Add(s);

            var localGame = new GameItem { Provider = "local", SourceInstance = "local", ItemId = "hades", Title = "Hades" };
            tracker.StartTracking(localGame, "Hades.exe");

            // 旧进程不应误触发“运行中”
            clock.AdvanceSeconds(1);
            tracker.PollOnce();
            Assert.Single(events);

            // 新 PID 的匹配进程启动后进入“运行中”
            clock.AdvanceSeconds(1);
            processes.Processes.Add(new ProcessEntry(201, "hades", null));
            tracker.PollOnce();
            Assert.Equal(2, events.Count);
            Assert.Equal("运行中", events[1].State);
        }

        // =========================================================================
        // C2.7: StandaloneGameSource 聚合去重排序、隐藏过滤、动作路由、时长写回与刷新
        // =========================================================================

        [Fact]
        public async Task StandaloneGameSource_AggregatesDeduplicatesFiltersRoutesActionsAndPersistsSessions()
        {
            string temp = CreateTempDir("standalone-source");
            try
            {
                string dataRoot = Path.Combine(temp, "userdata");
                string steamRoot = Path.Combine(temp, "Steam");
                string steamApps = Path.Combine(steamRoot, "steamapps");
                string epicDir = Path.Combine(temp, "EpicManifests");
                string xboxRoot = Path.Combine(temp, "XboxGames");
                string xboxGameDir = Path.Combine(xboxRoot, "Starfield", "Content");

                Directory.CreateDirectory(steamApps);
                Directory.CreateDirectory(epicDir);
                Directory.CreateDirectory(xboxGameDir);

                // 1) Steam 已安装两款：1245620（正常显示）与 570（将被隐藏）
                File.WriteAllText(Path.Combine(steamApps, "appmanifest_1245620.acf"),
                    "\"AppState\"\n{\n" +
                    "  \"appid\" \"1245620\"\n" +
                    "  \"name\" \"ELDEN RING\"\n" +
                    "  \"StateFlags\" \"4\"\n" +
                    "  \"installdir\" \"ELDEN RING\"\n" +
                    "  \"LastPlayed\" \"1700000000\"\n" +
                    "}\n", Encoding.UTF8);

                File.WriteAllText(Path.Combine(steamApps, "appmanifest_570.acf"),
                    "\"AppState\"\n{\n" +
                    "  \"appid\" \"570\"\n" +
                    "  \"name\" \"Dota 2\"\n" +
                    "  \"StateFlags\" \"4\"\n" +
                    "  \"installdir\" \"dota 2 beta\"\n" +
                    "}\n", Encoding.UTF8);

                // 2) Epic 已安装一款
                File.WriteAllText(Path.Combine(epicDir, "hades2.item"),
                    "{\n" +
                    "  \"DisplayName\": \"Hades II\",\n" +
                    "  \"AppName\": \"Hades2App\",\n" +
                    "  \"InstallLocation\": \"D:\\\\Epic\\\\Hades2\",\n" +
                    "  \"LaunchExecutable\": \"Ship/Hades2.exe\",\n" +
                    "  \"MainGameAppName\": \"Hades2App\",\n" +
                    "  \"bIsApplication\": true,\n" +
                    "  \"bIsIncompleteInstall\": false\n" +
                    "}\n", Encoding.UTF8);

                // 3) Xbox 已安装一款
                File.WriteAllText(Path.Combine(xboxGameDir, "MicrosoftGame.config"),
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n" +
                    "<Game configVersion=\"1\">\n" +
                    "  <Identity Name=\"BethesdaSoftworks.ProjectGold\" Publisher=\"CN=Test\" Version=\"1.0.0.0\" />\n" +
                    "  <ExecutableList>\n" +
                    "    <Executable Name=\"Starfield.exe\" Id=\"Game\" TargetDeviceFamily=\"PC\" />\n" +
                    "  </ExecutableList>\n" +
                    "  <ShellVisuals DefaultDisplayName=\"Starfield\" />\n" +
                    "</Game>\n", Encoding.UTF8);

                // 4) LocalCatalogStore：预置未安装 Steam 缓存（含与 1245620 重复的更高远端时长）、隐藏 570、手动本地游戏
                var store = new LocalCatalogStore(dataRoot);
                var remoteTime = new DateTime(2026, 4, 20, 8, 0, 0, DateTimeKind.Utc);
                store.UpdateRemoteSteamCache(new[]
                {
                    new RemoteSteamGame { AppId = "1245620", Name = "ELDEN RING", PlaytimeSeconds = 3600UL, LastPlayedUtc = remoteTime },
                    new RemoteSteamGame { AppId = "620", Name = "Portal 2", PlaytimeSeconds = 1200UL, LastPlayedUtc = null }
                });
                store.SetHidden(LocalCatalogStore.BuildKey("steam", "local", "570"), true);
                var manual = store.AddManualGame(new ManualGameEntry
                {
                    Id = "indie-celeste",
                    Title = "Celeste",
                    ExecutablePath = @"C:\Games\Celeste\Celeste.exe",
                    Arguments = "--windowed",
                    WorkingDirectory = @"C:\Games\Celeste",
                    Platform = "PC"
                });

                var clock = new FakeClock(new DateTime(2026, 5, 2, 18, 0, 0, DateTimeKind.Utc));
                var registry = new FakeWindowsRegistry();
                var processes = new FakeProcessInspector();
                var launcher = new FakeProcessLauncher();
                var installedApps = new FakeInstalledAppsInspector(
                    new InstalledAppInfo("BethesdaSoftworks.ProjectGold_3275kfvn8vcwc", Path.Combine(xboxRoot, "Starfield"), "Starfield"));

                var httpHandler = new FakeHttpMessageHandler(_ => new HttpResponseMessage(HttpStatusCode.OK)
                {
                    Content = new StringContent(
                        "{\"response\":{\"games\":[" +
                        "{\"appid\":1245620,\"name\":\"ELDEN RING\",\"playtime_forever\":60,\"rtime_last_played\":1776672000}," +
                        "{\"appid\":620,\"name\":\"Portal 2\",\"playtime_forever\":20,\"rtime_last_played\":0}," +
                        "{\"appid\":400,\"name\":\"Portal\",\"playtime_forever\":10,\"rtime_last_played\":0}" +
                        "]}}",
                        Encoding.UTF8,
                        "application/json")
                });

                using var tracker = new GameSessionTracker(registry, processes, () => clock.UtcNow, DeterministicOptions());
                using var source = new StandaloneGameSource(
                    catalogStore: store,
                    processLauncher: launcher,
                    registry: registry,
                    processInspector: processes,
                    installedAppsInspector: installedApps,
                    sessionTracker: tracker,
                    httpHandler: httpHandler,
                    options: new StandaloneGameSourceOptions
                    {
                        ScanSteam = true,
                        ScanEpic = true,
                        ScanXbox = true,
                        SteamRoot = steamRoot,
                        EpicManifestsDirectory = epicDir,
                        XboxScanRoots = new[] { xboxRoot },
                        SteamApiKey = "TEST_KEY",
                        SteamId64 = "76561198000000001",
                        AutoSyncOwnedSteam = true
                    },
                    clock: () => clock.UtcNow);

                int libraryChangedCount = 0;
                source.LibraryChanged += () => libraryChangedCount++;

                var sessionStates = new List<GameSessionState>();
                source.SessionChanged += s => sessionStates.Add(s);

                // 验证聚合去重、隐藏过滤与排序（最近游玩降序、名称升序）
                var items = source.Read();
                Assert.Equal(5, items.Count);
                Assert.DoesNotContain(items, g => g.ItemId == "570"); // 隐藏游戏已过滤
                Assert.Single(items, g => g.Provider == "steam" && g.ItemId == "1245620"); // 已安装与远端无重复

                // ELDEN RING 有最近游玩时间排第一，其余无最近游玩时间按名称升序：Celeste, Hades II, Portal 2, Starfield
                Assert.Equal(new[] { "ELDEN RING", "Celeste", "Hades II", "Portal 2", "Starfield" },
                    items.Select(i => i.Title).ToArray());

                var eldenRing = items.Single(i => i.ItemId == "1245620");
                var portal2 = items.Single(i => i.ItemId == "620");
                var hades2 = items.Single(i => i.Provider == "epic");
                var starfield = items.Single(i => i.Provider == "xbox");
                var celeste = items.Single(i => i.Provider == "local");

                Assert.True(eldenRing.IsInstalled);
                Assert.Equal(3600UL, eldenRing.Playtime);
                Assert.False(portal2.IsInstalled);
                Assert.Equal(true, portal2.CanInstall);
                Assert.Equal(false, portal2.CanStart);

                // 验证收藏写回与内存同步
                source.SetFavorite(celeste, true);
                Assert.True(celeste.Favorite);
                Assert.True(source.Read().Single(i => i.ItemId == manual.Id).Favorite);
                Assert.True(new LocalCatalogStore(dataRoot).Load().Overrides[LocalCatalogStore.BuildKey(celeste)].Favorite);
                Assert.Equal(1, libraryChangedCount);

                // 验证 Install 路由（Steam 未安装游戏）
                source.Install(portal2);
                Assert.Contains("steam://install/620", launcher.LaunchedUris);

                // 验证四平台 Start 路由
                source.Start(hades2);
                Assert.Contains("com.epicgames.launcher://apps/Hades2App?action=launch&silent=true", launcher.LaunchedUris);
                tracker.StopTracking();

                source.Start(starfield);
                Assert.Contains(launcher.LaunchedExecutables, e =>
                    e.Executable == "explorer.exe"
                    && e.Arguments == @"shell:AppsFolder\BethesdaSoftworks.ProjectGold_3275kfvn8vcwc!Game");
                tracker.StopTracking();

                source.Start(celeste);
                Assert.Contains(launcher.LaunchedExecutables, e =>
                    e.Executable == @"C:\Games\Celeste\Celeste.exe"
                    && e.Arguments == "--windowed"
                    && e.WorkingDirectory == @"C:\Games\Celeste");
                tracker.StopTracking();

                // 验证 Steam 启动 + 会话完整结束自动写回时长（保留 3600s 远端基线 + 60s 本次游玩 = 3660s）与最近游玩时间
                sessionStates.Clear();
                source.Start(eldenRing);
                Assert.Contains("steam://rungameid/1245620", launcher.LaunchedUris);

                clock.AdvanceSeconds(2);
                registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 1245620);
                tracker.PollOnce(); // 进入运行中（T+2s）

                clock.AdvanceSeconds(58);
                registry.SetInt(SteamScanner.SteamRegistrySubKey, GameSessionTracker.RunningAppIdValueName, 0);
                tracker.PollOnce(); // miss 1（T+60s）

                clock.AdvanceSeconds(2);
                tracker.PollOnce(); // miss 2（T+62s -> 退出，游玩 60s）

                Assert.Equal(new[] { "启动中", "运行中", "已退出" }, sessionStates.Select(s => s.State).ToArray());
                Assert.False(sessionStates.Last().Busy);

                var updatedElden = source.Read().Single(i => i.ItemId == "1245620");
                Assert.Equal(3660UL, updatedElden.Playtime);
                Assert.Equal(clock.UtcNow, updatedElden.LastActivity);

                var persistedOverride = new LocalCatalogStore(dataRoot).Load().Overrides[LocalCatalogStore.BuildKey(eldenRing)];
                Assert.Equal(3660UL, persistedOverride.PlaytimeSeconds);
                Assert.Equal(clock.UtcNow, persistedOverride.LastActivityUtc);

                // 验证 RefreshAsync 拉取 Steam 远端并合并新增未安装游戏，列表无变化时不重复通知
                int beforeRefreshEvents = libraryChangedCount;
                await source.RefreshAsync(CancellationToken.None);
                Assert.Equal(1, httpHandler.CallCount);
                Assert.Equal(beforeRefreshEvents + 1, libraryChangedCount);
                Assert.Contains(source.Read(), g => g.Provider == "steam" && g.ItemId == "400" && !g.IsInstalled);

                // 第二次强制刷新结果一致，不应重复触发 LibraryChanged
                await source.RefreshAsync(CancellationToken.None, force: true);
                Assert.Equal(2, httpHandler.CallCount);
                Assert.Equal(beforeRefreshEvents + 1, libraryChangedCount);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public void ToQuickPanelId_MapsNullExistingGuidAndNonGuidItemsDeterministically()
        {
            Assert.Equal("home", StandaloneGameSource.ToQuickPanelId(null));
            Assert.Equal("home", StandaloneGameSource.ToQuickPanelId(new GameItem { Provider = "steam", ItemId = "   " }));

            var knownGuid = new Guid("A1B2C3D4-E5F6-4789-ABCD-0123456789EF");
            Assert.Equal(
                knownGuid.ToString("D"),
                StandaloneGameSource.ToQuickPanelId(new GameItem
                {
                    Provider = "playnite",
                    SourceInstance = "local",
                    ItemId = knownGuid.ToString("N").ToUpperInvariant()
                }));

            var steamItem = new GameItem { Provider = "steam", SourceInstance = "local", ItemId = "1245620" };
            var steamItemDifferentCase = new GameItem { Provider = "STEAM", SourceInstance = "LOCAL", ItemId = "1245620" };
            var epicItem = new GameItem { Provider = "epic", SourceInstance = "local", ItemId = "Sugar" };
            var xboxItem = new GameItem { Provider = "xbox", SourceInstance = "local", ItemId = "BethesdaSoftworks.ProjectGold_3275kfvn8vcwc!Game" };
            var localItem = new GameItem { Provider = "local", SourceInstance = "local", ItemId = "indie-celeste" };

            string steamId1 = StandaloneGameSource.ToQuickPanelId(steamItem);
            string steamId2 = StandaloneGameSource.ToQuickPanelId(steamItemDifferentCase);
            string epicId = StandaloneGameSource.ToQuickPanelId(epicItem);
            string xboxId = StandaloneGameSource.ToQuickPanelId(xboxItem);
            string localId = StandaloneGameSource.ToQuickPanelId(localItem);

            Assert.Equal(steamId1, steamId2);
            foreach (string id in new[] { steamId1, epicId, xboxId, localId })
            {
                Assert.True(Guid.TryParse(id, out Guid parsed));
                Assert.Equal(parsed.ToString("D"), id);
            }

            Assert.Equal(4, new HashSet<string>(new[] { steamId1, epicId, xboxId, localId }).Count);
        }

        private sealed class CountingSteamScanner : ISteamLibraryScanner
        {
            private readonly Func<CancellationToken, Task<IReadOnlyList<RemoteSteamGame>>>? remoteResponder;
            public int LocalScanCount { get; private set; }
            public int RemoteFetchCount { get; private set; }

            public CountingSteamScanner(Func<CancellationToken, Task<IReadOnlyList<RemoteSteamGame>>>? remoteResponder = null)
            {
                this.remoteResponder = remoteResponder;
            }

            public IReadOnlyList<GameItem> ScanInstalled(string? steamRoot = null)
            {
                LocalScanCount++;
                return new[]
                {
                    new GameItem
                    {
                        Provider = "steam",
                        SourceInstance = "local",
                        ItemId = "1245620",
                        SourceId = "1245620",
                        Title = "ELDEN RING",
                        Platform = "Steam",
                        IsInstalled = true,
                        CanStart = true,
                        CanInstall = false
                    }
                };
            }

            public Task<IReadOnlyList<RemoteSteamGame>> FetchOwnedAsync(
                string apiKey,
                string steamId64,
                HttpMessageHandler? handler = null,
                CancellationToken token = default)
            {
                RemoteFetchCount++;
                if (remoteResponder != null)
                    return remoteResponder(token);
                return Task.FromResult<IReadOnlyList<RemoteSteamGame>>(Array.Empty<RemoteSteamGame>());
            }
        }

        [Fact]
        public async Task StandaloneGameSource_RefreshAsync_SingleFlightSkipsReentry()
        {
            string temp = CreateTempDir("source-singleflight");
            try
            {
                var store = new LocalCatalogStore(temp);
                var launcher = new FakeProcessLauncher();
                var clock = new FakeClock(new DateTime(2026, 6, 1, 10, 0, 0, DateTimeKind.Utc));
                var entered = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
                var release = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);

                var scanner = new CountingSteamScanner(async ct =>
                {
                    entered.TrySetResult(true);
                    await release.Task.WaitAsync(ct);
                    return new[] { new RemoteSteamGame { AppId = "620", Name = "Portal 2" } };
                });

                using var source = new StandaloneGameSource(
                    catalogStore: store,
                    processLauncher: launcher,
                    steamScanner: scanner,
                    options: new StandaloneGameSourceOptions
                    {
                        ScanSteam = true,
                        ScanEpic = false,
                        ScanXbox = false,
                        SteamApiKey = "TEST_KEY",
                        SteamId64 = "76561198000000001",
                        AutoSyncOwnedSteam = true
                    },
                    clock: () => clock.UtcNow);

                Task firstRefresh = source.RefreshAsync(CancellationToken.None);
                await entered.Task.WaitAsync(TimeSpan.FromSeconds(2));

                // 重入刷新应立即跳过，不触发第二次远端拉取或本地重扫
                await source.RefreshAsync(CancellationToken.None, force: true);
                Assert.Equal(1, scanner.RemoteFetchCount);
                Assert.Equal(0, scanner.LocalScanCount);

                release.TrySetResult(true);
                await firstRefresh;
                Assert.Equal(1, scanner.RemoteFetchCount);
                Assert.Equal(1, scanner.LocalScanCount);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public async Task StandaloneGameSource_RefreshAsync_ThrottlesLocal60sAndRemote10mUnlessForced()
        {
            string temp = CreateTempDir("source-cooldown");
            try
            {
                var store = new LocalCatalogStore(temp);
                var launcher = new FakeProcessLauncher();
                var clock = new FakeClock(new DateTime(2026, 6, 1, 12, 0, 0, DateTimeKind.Utc));
                var scanner = new CountingSteamScanner();

                using var source = new StandaloneGameSource(
                    catalogStore: store,
                    processLauncher: launcher,
                    steamScanner: scanner,
                    options: new StandaloneGameSourceOptions
                    {
                        ScanSteam = true,
                        ScanEpic = false,
                        ScanXbox = false,
                        SteamApiKey = "TEST_KEY",
                        SteamId64 = "76561198000000001",
                        AutoSyncOwnedSteam = true
                    },
                    clock: () => clock.UtcNow);

                // 首次刷新：本地与远端均执行
                await source.RefreshAsync(CancellationToken.None);
                Assert.Equal(1, scanner.LocalScanCount);
                Assert.Equal(1, scanner.RemoteFetchCount);

                // 30 秒内：本地（60s）与远端（10m）均命中冷却跳过
                clock.AdvanceSeconds(30);
                await source.RefreshAsync(CancellationToken.None);
                Assert.Equal(1, scanner.LocalScanCount);
                Assert.Equal(1, scanner.RemoteFetchCount);

                // 累计 61 秒：本地放行重扫，远端仍在 10 分钟冷却内跳过
                clock.AdvanceSeconds(31);
                await source.RefreshAsync(CancellationToken.None);
                Assert.Equal(2, scanner.LocalScanCount);
                Assert.Equal(1, scanner.RemoteFetchCount);

                // 累计 10 分钟 1 秒：本地与远端同时放行
                clock.AdvanceSeconds(540);
                await source.RefreshAsync(CancellationToken.None);
                Assert.Equal(3, scanner.LocalScanCount);
                Assert.Equal(2, scanner.RemoteFetchCount);

                // 立即强制刷新：跳过冷却立即执行本地与远端
                clock.AdvanceSeconds(1);
                await source.RefreshAsync(CancellationToken.None, force: true);
                Assert.Equal(4, scanner.LocalScanCount);
                Assert.Equal(3, scanner.RemoteFetchCount);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public void ProcessSessionTracker_IgnoresSharedSystemDirectory_WhenManualGameInSystem32()
        {
            var clock = new FakeClock(new DateTime(2026, 6, 2, 12, 0, 0, DateTimeKind.Utc));
            var inspector = new FakeProcessInspector
            {
                Processes = new List<ProcessEntry>
                {
                    new ProcessEntry { Id = 100, Name = "svchost", ExecutablePath = @"C:\Windows\System32\svchost.exe" },
                    new ProcessEntry { Id = 101, Name = "conhost", ExecutablePath = @"C:\Windows\System32\conhost.exe" }
                }
            };

            using var tracker = new GameSessionTracker(null, inspector, () => clock.UtcNow, DeterministicOptions());
            var completions = new List<(GameItem Item, ulong Seconds, DateTime EndedUtc)>();
            tracker.SessionCompleted += (item, sec, end) => completions.Add((item, sec, end));

            var manualItem = new GameItem
            {
                Provider = "local",
                SourceInstance = "local",
                ItemId = "manual-notepad",
                Title = "Notepad Test",
                IsInstalled = true,
                InstallDirectory = @"C:\Windows\System32"
            };

            tracker.StartTracking(manualItem, "notepad.exe");
            Assert.True(tracker.IsTracking);

            // 启动前已有 svchost/conhost，且随后又有新的 System32 无关进程产生，也不应误判 notepad 在运行
            clock.AdvanceSeconds(1);
            inspector.Processes.Add(new ProcessEntry { Id = 102, Name = "taskhostw", ExecutablePath = @"C:\Windows\System32\taskhostw.exe" });
            tracker.PollOnce();
            Assert.Equal("启动中", tracker.CurrentState.State);

            // 真正的 notepad.exe 启动 -> 进入运行中
            clock.AdvanceSeconds(1);
            inspector.Processes.Add(new ProcessEntry { Id = 200, Name = "notepad", ExecutablePath = @"C:\Windows\System32\notepad.exe" });
            tracker.PollOnce();
            Assert.Equal("运行中", tracker.CurrentState.State);

            // 运行 5 秒后关闭 notepad.exe（System32 下其他进程仍在运行）
            clock.AdvanceSeconds(5);
            inspector.Processes.RemoveAll(p => p.Id == 200);
            for (int i = 0; i < 4; i++)
            {
                clock.AdvanceSeconds(1);
                tracker.PollOnce();
            }

            Assert.False(tracker.IsTracking);
            Assert.Equal("已退出", tracker.CurrentState.State);
            var completion = Assert.Single(completions);
            Assert.Equal("manual-notepad", completion.Item.ItemId);
            Assert.True(completion.Seconds >= 5UL);
        }
    }
}
