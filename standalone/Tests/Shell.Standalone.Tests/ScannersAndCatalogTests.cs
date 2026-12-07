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
    public sealed class ScannersAndCatalogTests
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

        private sealed class FakeInstalledAppsInspector : IInstalledAppsInspector
        {
            private readonly IReadOnlyList<InstalledAppInfo> apps;
            public FakeInstalledAppsInspector(params InstalledAppInfo[] apps) { this.apps = apps; }
            public IReadOnlyList<InstalledAppInfo> ListInstalledApps() => apps;
        }

        private sealed class FakeHttpMessageHandler : HttpMessageHandler
        {
            private readonly Func<HttpRequestMessage, HttpResponseMessage> responder;
            public HttpRequestMessage LastRequest { get; private set; }

            public FakeHttpMessageHandler(Func<HttpRequestMessage, HttpResponseMessage> responder)
            {
                this.responder = responder;
            }

            protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
            {
                LastRequest = request;
                return Task.FromResult(responder(request));
            }
        }

        // =========================================================================
        // C2.1: VDF/ACF Parser & SteamScanner (Local + Remote Owned Games)
        // =========================================================================

        [Fact]
        public void VdfParser_HandlesNestedBlocksEscapesCommentsUnicodeAndCaseInsensitiveKeys()
        {
            string vdf = "\uFEFF" +
                "// Steam library manifest\n" +
                "\"AppState\"\n" +
                "{\n" +
                "\t\"appid\"\t\t\"2358720\" // Black Myth\n" +
                "\t\"name\"\t\t\"黑神话：悟空 \\\"标准版\\\"\"\n" +
                "\t\"installdir\"\t\"BlackMythWukong\\\\Binaries\\nMain\"\n" +
                "\t\"Nested\"\n" +
                "\t{\n" +
                "\t\t\"Path\"\t\"C:\\\\Program Files (x86)\\\\Steam\"\n" +
                "\t\t\"Deep\"\n" +
                "\t\t{\n" +
                "\t\t\t\"Flag\"\t\"1\" [$WIN32]\n" +
                "\t\t}\n" +
                "\t}\n" +
                "}\n";

            var root = VdfParser.Parse(vdf);
            var appState = root["appstate"];
            Assert.NotNull(appState);
            Assert.True(appState.IsObject);
            Assert.Equal("2358720", appState.GetString("APPID"));
            Assert.Equal("黑神话：悟空 \"标准版\"", appState.GetString("Name"));
            Assert.Equal("BlackMythWukong\\Binaries\nMain", appState.GetString("installdir"));
            Assert.Equal(@"C:\Program Files (x86)\Steam", appState["nested"]?.GetString("path"));
            Assert.Equal("1", appState["NESTED"]?["deep"]?.GetString("flag"));
        }

        [Fact]
        public void VdfParser_MalformedInput_ThrowsInStrictModeAndRecoversInLenientMode()
        {
            string unclosedBlock = "\"AppState\" { \"appid\" \"620\" \"name\" \"Portal 2\"";
            Assert.Throws<FormatException>(() => VdfParser.Parse(unclosedBlock));
            Assert.False(VdfParser.TryParse(unclosedBlock, out var failedRoot, out var err));
            Assert.Null(failedRoot);
            Assert.False(string.IsNullOrWhiteSpace(err));

            var lenient = VdfParser.ParseLenient(unclosedBlock, out var warnings);
            Assert.NotEmpty(warnings);
            Assert.Equal("620", lenient["AppState"]?.GetString("appid"));
            Assert.Equal("Portal 2", lenient["AppState"]?.GetString("name"));

            string unterminatedString = "\"AppState\" { \"name\" \"Broken";
            Assert.Throws<FormatException>(() => VdfParser.Parse(unterminatedString));

            string extraClosingBrace = "\"AppState\" { \"appid\" \"620\" } }";
            Assert.Throws<FormatException>(() => VdfParser.Parse(extraClosingBrace));
        }

        [Fact]
        public void SteamScanner_ScansMultipleLibrariesFiltersToolsAndResolvesAssets()
        {
            string temp = CreateTempDir("steam-scan");
            try
            {
                string steamRoot = Path.Combine(temp, "Steam");
                string secondLib = Path.Combine(temp, "GamesLib");
                Directory.CreateDirectory(Path.Combine(steamRoot, "steamapps", "common", "BlackMythWukong"));
                Directory.CreateDirectory(Path.Combine(secondLib, "steamapps", "common", "Cyberpunk 2077"));

                // 新版 libraryfolders.vdf（带转义反斜杠路径与多库目录）
                string escapedRoot = steamRoot.Replace("\\", "\\\\");
                string escapedSecond = secondLib.Replace("\\", "\\\\");
                File.WriteAllText(Path.Combine(steamRoot, "steamapps", "libraryfolders.vdf"),
                    "\"libraryfolders\"\n{\n" +
                    "  \"0\" { \"path\" \"" + escapedRoot + "\" \"apps\" { \"2358720\" \"1\" } }\n" +
                    "  \"1\" { \"path\" \"" + escapedSecond + "\" \"apps\" { \"1091500\" \"1\" } }\n" +
                    "}\n", Encoding.UTF8);

                // 有效中文游戏（主库）
                File.WriteAllText(Path.Combine(steamRoot, "steamapps", "appmanifest_2358720.acf"),
                    "\"AppState\"\n{\n" +
                    "  \"appid\" \"2358720\"\n" +
                    "  \"name\" \"黑神话：悟空\"\n" +
                    "  \"StateFlags\" \"4\"\n" +
                    "  \"installdir\" \"BlackMythWukong\"\n" +
                    "  \"LastPlayed\" \"1724140800\"\n" +
                    "}\n", Encoding.UTF8);

                // Steamworks Common Redistributables（应过滤）
                File.WriteAllText(Path.Combine(steamRoot, "steamapps", "appmanifest_228980.acf"),
                    "\"AppState\"\n{\n" +
                    "  \"appid\" \"228980\"\n" +
                    "  \"name\" \"Steamworks Common Redistributables\"\n" +
                    "  \"StateFlags\" \"4\"\n" +
                    "  \"installdir\" \"Steamworks Shared\"\n" +
                    "}\n", Encoding.UTF8);

                // StateFlags 异常（未完成安装，不含 4 标志，应过滤）
                File.WriteAllText(Path.Combine(steamRoot, "steamapps", "appmanifest_570.acf"),
                    "\"AppState\"\n{\n" +
                    "  \"appid\" \"570\"\n" +
                    "  \"name\" \"Dota 2\"\n" +
                    "  \"StateFlags\" \"1026\"\n" +
                    "  \"installdir\" \"dota 2 beta\"\n" +
                    "}\n", Encoding.UTF8);

                // 空名称（应过滤）
                File.WriteAllText(Path.Combine(steamRoot, "steamapps", "appmanifest_440.acf"),
                    "\"AppState\"\n{\n" +
                    "  \"appid\" \"440\"\n" +
                    "  \"name\" \"   \"\n" +
                    "  \"StateFlags\" \"4\"\n" +
                    "}\n", Encoding.UTF8);

                // 损坏的 ACF 文件（应安全跳过不影响其他游戏）
                File.WriteAllText(Path.Combine(steamRoot, "steamapps", "appmanifest_999999.acf"),
                    "\"AppState\" { \"appid\" \"999999\" \"name\" \"Broken", Encoding.UTF8);

                // 有效游戏（第二库目录）
                File.WriteAllText(Path.Combine(secondLib, "steamapps", "appmanifest_1091500.acf"),
                    "\"AppState\"\n{\n" +
                    "  \"appid\" \"1091500\"\n" +
                    "  \"name\" \"赛博朋克 2077\"\n" +
                    "  \"StateFlags\" \"6\"\n" +
                    "  \"installdir\" \"Cyberpunk 2077\"\n" +
                    "}\n", Encoding.UTF8);

                // 本地 librarycache 素材优先级测试
                string cache2358720 = Path.Combine(steamRoot, "appcache", "librarycache", "2358720");
                Directory.CreateDirectory(cache2358720);
                string cover2x = Path.Combine(cache2358720, "library_600x900_2x.jpg");
                string cover1x = Path.Combine(cache2358720, "library_600x900.jpg");
                string hero2x = Path.Combine(cache2358720, "library_hero_2x.jpg");
                File.WriteAllBytes(cover2x, new byte[] { 1, 2, 3 });
                File.WriteAllBytes(cover1x, new byte[] { 1, 2, 3 });
                File.WriteAllBytes(hero2x, new byte[] { 4, 5, 6 });

                string cache1091500 = Path.Combine(steamRoot, "appcache", "librarycache", "1091500");
                Directory.CreateDirectory(cache1091500);
                string headerFallback = Path.Combine(cache1091500, "header.jpg");
                string hero1x = Path.Combine(cache1091500, "library_hero.jpg");
                File.WriteAllBytes(headerFallback, new byte[] { 7, 8, 9 });
                File.WriteAllBytes(hero1x, new byte[] { 10, 11, 12 });

                // 通过注册表自动解析 SteamPath
                var reg = new FakeWindowsRegistry();
                reg.SetString(SteamScanner.SteamRegistrySubKey, SteamScanner.SteamPathValueName, steamRoot);
                var scanner = new SteamScanner(reg);

                var games = scanner.ScanInstalled();
                Assert.Equal(2, games.Count);

                var wukong = Assert.Single(games, g => g.ItemId == "2358720");
                Assert.Equal("steam", wukong.Provider);
                Assert.Equal("local", wukong.SourceInstance);
                Assert.Equal("2358720", wukong.SourceId);
                Assert.Equal("Steam", wukong.Platform);
                Assert.Equal("黑神话：悟空", wukong.Title);
                Assert.True(wukong.IsInstalled);
                Assert.Equal(true, wukong.CanStart);
                Assert.Equal(false, wukong.CanInstall);
                Assert.Equal(Path.Combine(steamRoot, "steamapps", "common", "BlackMythWukong"), wukong.InstallDirectory);
                Assert.Equal(cover2x, wukong.CoverPath);
                Assert.Equal(hero2x, wukong.BackgroundPath);
                Assert.Equal(DateTimeOffset.FromUnixTimeSeconds(1724140800).UtcDateTime, wukong.LastActivity);

                var cyberpunk = Assert.Single(games, g => g.ItemId == "1091500");
                Assert.Equal("赛博朋克 2077", cyberpunk.Title);
                Assert.Equal(Path.Combine(secondLib, "steamapps", "common", "Cyberpunk 2077"), cyberpunk.InstallDirectory);
                Assert.Equal(headerFallback, cyberpunk.CoverPath);
                Assert.Equal(hero1x, cyberpunk.BackgroundPath);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public async Task SteamScanner_FetchOwnedAsyncAndMerge_ParsesMinutesToSecondsAndMergesUninstalled()
        {
            string payload = @"{
                ""response"": {
                    ""game_count"": 3,
                    ""games"": [
                        { ""appid"": 2358720, ""name"": ""黑神话：悟空"", ""playtime_forever"": 120, ""rtime_last_played"": 1725000000 },
                        { ""appid"": 620, ""name"": ""Portal 2"", ""playtime_forever"": 45, ""rtime_last_played"": 0 },
                        { ""appid"": 228980, ""name"": ""Steamworks Common Redistributables"", ""playtime_forever"": 0, ""rtime_last_played"": 0 }
                    ]
                }
            }";

            var handler = new FakeHttpMessageHandler(req => new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent(payload, Encoding.UTF8, "application/json")
            });

            var scanner = new SteamScanner();
            var owned = await scanner.FetchOwnedAsync("MY_KEY", "76561198000000001", handler, CancellationToken.None);

            Assert.NotNull(handler.LastRequest);
            string uri = handler.LastRequest.RequestUri.ToString();
            Assert.Contains("key=MY_KEY", uri);
            Assert.Contains("steamid=76561198000000001", uri);
            Assert.Contains("include_appinfo=1", uri);
            Assert.Contains("include_played_free_games=1", uri);

            Assert.Equal(2, owned.Count);
            var remoteWukong = Assert.Single(owned, g => g.AppId == "2358720");
            Assert.Equal(7200UL, remoteWukong.PlaytimeSeconds);
            Assert.Equal(DateTimeOffset.FromUnixTimeSeconds(1725000000).UtcDateTime, remoteWukong.LastPlayedUtc);

            var remotePortal = Assert.Single(owned, g => g.AppId == "620");
            Assert.Equal(2700UL, remotePortal.PlaytimeSeconds);
            Assert.Null(remotePortal.LastPlayedUtc);

            // 合并本地已装 + 远端未装
            var installed = new[]
            {
                new GameItem
                {
                    Provider = "steam",
                    SourceInstance = "local",
                    ItemId = "2358720",
                    SourceId = "2358720",
                    Title = "黑神话：悟空",
                    Platform = "Steam",
                    IsInstalled = true,
                    CanStart = true,
                    CanInstall = false,
                    Playtime = 100UL,
                    InstallDirectory = "/games/wukong"
                }
            };

            var merged = SteamScanner.MergeOwnedGames(installed, owned);
            Assert.Equal(2, merged.Count);

            var mergedWukong = Assert.Single(merged, g => g.ItemId == "2358720");
            Assert.True(mergedWukong.IsInstalled);
            Assert.Equal(true, mergedWukong.CanStart);
            Assert.Equal(false, mergedWukong.CanInstall);
            Assert.Equal(7200UL, mergedWukong.Playtime);
            Assert.Equal(DateTimeOffset.FromUnixTimeSeconds(1725000000).UtcDateTime, mergedWukong.LastActivity);

            var mergedPortal = Assert.Single(merged, g => g.ItemId == "620");
            Assert.False(mergedPortal.IsInstalled);
            Assert.Equal(false, mergedPortal.CanStart);
            Assert.Equal(true, mergedPortal.CanInstall);
            Assert.Equal(2700UL, mergedPortal.Playtime);
            Assert.Equal("Portal 2", mergedPortal.Title);
        }

        [Fact]
        public void SteamScanner_RejectsSignedOrWhitespaceAppIdsAndOutOfBoundsInstallDir()
        {
            string temp = CreateTempDir("steam-bounds");
            try
            {
                string steamRoot = Path.Combine(temp, "Steam");
                string steamApps = Path.Combine(steamRoot, "steamapps");
                Directory.CreateDirectory(Path.Combine(steamApps, "common"));

                // 非法 AppID：前导 + 号与空白均应被 NumberStyles.None 拒绝
                File.WriteAllText(Path.Combine(steamApps, "appmanifest_plus.acf"),
                    "\"AppState\"\n{\n  \"appid\" \"+123\"\n  \"name\" \"Plus Game\"\n  \"StateFlags\" \"4\"\n  \"installdir\" \"PlusGame\"\n}\n", Encoding.UTF8);
                File.WriteAllText(Path.Combine(steamApps, "appmanifest_space.acf"),
                    "\"AppState\"\n{\n  \"appid\" \" 456\"\n  \"name\" \"Space Game\"\n  \"StateFlags\" \"4\"\n  \"installdir\" \"SpaceGame\"\n}\n", Encoding.UTF8);

                // 越界 installdir：.. 穿越与绝对路径必须被拦截为 null
                File.WriteAllText(Path.Combine(steamApps, "appmanifest_1001.acf"),
                    "\"AppState\"\n{\n  \"appid\" \"1001\"\n  \"name\" \"Traversal Win\"\n  \"StateFlags\" \"4\"\n  \"installdir\" \"..\\\\..\\\\outside\"\n}\n", Encoding.UTF8);
                File.WriteAllText(Path.Combine(steamApps, "appmanifest_1002.acf"),
                    "\"AppState\"\n{\n  \"appid\" \"1002\"\n  \"name\" \"Traversal Posix\"\n  \"StateFlags\" \"4\"\n  \"installdir\" \"../../outside\"\n}\n", Encoding.UTF8);
                File.WriteAllText(Path.Combine(steamApps, "appmanifest_1003.acf"),
                    "\"AppState\"\n{\n  \"appid\" \"1003\"\n  \"name\" \"Rooted Dir\"\n  \"StateFlags\" \"4\"\n  \"installdir\" \"/etc/passwd\"\n}\n", Encoding.UTF8);

                var scanner = new SteamScanner();
                var games = scanner.ScanInstalled(steamRoot);

                Assert.DoesNotContain(games, g => g.Title == "Plus Game" || g.Title == "Space Game");
                Assert.Equal(3, games.Count);
                Assert.All(games, g => Assert.Null(g.InstallDirectory));

                // MergeOwnedGames 同样拒绝前导 + 与空白 AppID
                var merged = SteamScanner.MergeOwnedGames(
                    Array.Empty<GameItem>(),
                    new[]
                    {
                        new RemoteSteamGame { AppId = "+789", Name = "Plus Remote" },
                        new RemoteSteamGame { AppId = " 789", Name = "Space Remote" },
                        new RemoteSteamGame { AppId = "789", Name = "Valid Remote" }
                    });
                var valid = Assert.Single(merged);
                Assert.Equal("789", valid.ItemId);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public async Task SteamScanner_FetchOwnedAsync_RedactsApiKeyOnErrors()
        {
            const string secretKey = "SECRET_STEAM_KEY_999";
            var scanner = new SteamScanner();

            // 1. HTTP 403 状态码异常不包含密钥，仅保留状态码摘要
            var forbiddenHandler = new FakeHttpMessageHandler(_ => new HttpResponseMessage(HttpStatusCode.Forbidden));
            var httpEx = await Assert.ThrowsAsync<HttpRequestException>(() =>
                scanner.FetchOwnedAsync(secretKey, "76561198000000001", forbiddenHandler, CancellationToken.None));
            Assert.Contains("403", httpEx.Message);
            Assert.DoesNotContain(secretKey, httpEx.ToString(), StringComparison.Ordinal);

            // 2. 底层网络异常消息携带完整带 key= URI 时必须脱敏且不暴露原始内部异常
            var leakingHandler = new FakeHttpMessageHandler(req =>
                throw new HttpRequestException("Connection failed for " + req.RequestUri!.AbsoluteUri));
            var netEx = await Assert.ThrowsAsync<HttpRequestException>(() =>
                scanner.FetchOwnedAsync(secretKey, "76561198000000001", leakingHandler, CancellationToken.None));
            Assert.DoesNotContain(secretKey, netEx.ToString(), StringComparison.Ordinal);
            Assert.Contains("key=***", netEx.Message, StringComparison.Ordinal);
        }

        // =========================================================================
        // C2.2: EpicScanner
        // =========================================================================

        [Fact]
        public void EpicScanner_IdentifiesMainGamesSkipsDlcIncompleteAndInvalidItems()
        {
            string temp = CreateTempDir("epic-scan");
            try
            {
                // 正常主游戏
                File.WriteAllText(Path.Combine(temp, "01_control.item"), @"{
                    ""bIsIncompleteInstall"": false,
                    ""bIsApplication"": true,
                    ""DisplayName"": ""Control"",
                    ""AppName"": ""Calluna"",
                    ""MainGameAppName"": ""Calluna"",
                    ""CatalogNamespace"": ""calluna"",
                    ""CatalogItemId"": ""abc123"",
                    ""InstallLocation"": ""D:\\EpicGames\\Control"",
                    ""LaunchExecutable"": ""Control_DX12.exe"",
                    ""AppCategories"": [""public"", ""games"", ""applications""]
                }", Encoding.UTF8);

                // DLC（MainGameAppName != AppName，应跳过）
                File.WriteAllText(Path.Combine(temp, "02_dlc.item"), @"{
                    ""bIsIncompleteInstall"": false,
                    ""DisplayName"": ""Control - The Foundation DLC"",
                    ""AppName"": ""CallunaDLC1"",
                    ""MainGameAppName"": ""Calluna"",
                    ""InstallLocation"": ""D:\\EpicGames\\Control"",
                    ""LaunchExecutable"": ""Control_DX12.exe""
                }", Encoding.UTF8);

                // 未完成安装（bIsIncompleteInstall == true，应跳过）
                File.WriteAllText(Path.Combine(temp, "03_incomplete.item"), @"{
                    ""bIsIncompleteInstall"": true,
                    ""DisplayName"": ""Alan Wake 2"",
                    ""AppName"": ""AlanWake2"",
                    ""MainGameAppName"": ""AlanWake2"",
                    ""InstallLocation"": ""D:\\EpicGames\\AlanWake2"",
                    ""LaunchExecutable"": ""AlanWake2.exe""
                }", Encoding.UTF8);

                // 缺少启动程序（空 LaunchExecutable，应跳过）
                File.WriteAllText(Path.Combine(temp, "04_noexe.item"), @"{
                    ""bIsIncompleteInstall"": false,
                    ""DisplayName"": ""Artbook"",
                    ""AppName"": ""ArtbookApp"",
                    ""InstallLocation"": ""D:\\EpicGames\\Artbook"",
                    ""LaunchExecutable"": """"
                }", Encoding.UTF8);

                // 虚幻引擎（应跳过）
                File.WriteAllText(Path.Combine(temp, "05_ue.item"), @"{
                    ""bIsIncompleteInstall"": false,
                    ""DisplayName"": ""Unreal Engine 5.4"",
                    ""AppName"": ""UE_5.4"",
                    ""InstallLocation"": ""D:\\EpicGames\\UE_5.4"",
                    ""LaunchExecutable"": ""Engine\\Binaries\\Win64\\UnrealEditor.exe"",
                    ""AppCategories"": [""public"", ""engines""]
                }", Encoding.UTF8);

                // 损坏 JSON（应安全跳过）
                File.WriteAllText(Path.Combine(temp, "06_corrupt.item"), "{ broken json", Encoding.UTF8);

                var scanner = new EpicScanner();
                var entries = scanner.ScanEntries(temp);

                var entry = Assert.Single(entries);
                Assert.Equal("epic", entry.Item.Provider);
                Assert.Equal("local", entry.Item.SourceInstance);
                Assert.Equal("Calluna", entry.Item.ItemId);
                Assert.Equal("Calluna", entry.Item.SourceId);
                Assert.Equal("Epic", entry.Item.Platform);
                Assert.Equal("Control", entry.Item.Title);
                Assert.Equal(@"D:\EpicGames\Control", entry.Item.InstallDirectory);
                Assert.True(entry.Item.IsInstalled);
                Assert.Equal(true, entry.Item.CanStart);
                Assert.Equal(false, entry.Item.CanInstall);
                Assert.Equal("Control_DX12.exe", entry.LaunchExecutable);
                Assert.Equal("com.epicgames.launcher://apps/calluna%3Aabc123%3ACalluna?action=launch&silent=true", entry.LaunchUri);

                // ScanInstalled 与 ScanEntries 一致
                var items = scanner.ScanInstalled(temp);
                Assert.Single(items);
                Assert.Equal("Calluna", items[0].ItemId);

                // 仅传 AppName 的启动 URI 构造
                Assert.Equal("com.epicgames.launcher://apps/Calluna?action=launch&silent=true", EpicScanner.BuildLaunchUri("Calluna"));
            }
            finally
            {
                TryDelete(temp);
            }
        }

        // =========================================================================
        // C2.3: XboxScanner
        // =========================================================================

        [Fact]
        public void XboxScanner_ParsesMicrosoftGameConfigMultiExeLogoAndResourceFallback()
        {
            string temp = CreateTempDir("xbox-scan");
            try
            {
                string xboxRoot = Path.Combine(temp, "XboxGames");

                // 游戏 1：位于 Content/MicrosoftGame.config，含多可执行项（DevOnly + XboxOne + PC）、相对 Logo、ms-resource 名称回退到 InstalledAppInfo.DisplayName
                string fh5Root = Path.Combine(xboxRoot, "Forza Horizon 5");
                string fh5Content = Path.Combine(fh5Root, "Content");
                Directory.CreateDirectory(Path.Combine(fh5Content, "Assets"));
                string fh5Logo480 = Path.Combine(fh5Content, "Assets", "Logo480.png");
                string fh5Logo150 = Path.Combine(fh5Content, "Assets", "Logo150.png");
                string fh5Splash = Path.Combine(fh5Content, "Assets", "Splash.png");
                File.WriteAllBytes(fh5Logo480, new byte[] { 1 });
                File.WriteAllBytes(fh5Logo150, new byte[] { 2 });
                File.WriteAllBytes(fh5Splash, new byte[] { 3 });

                File.WriteAllText(Path.Combine(fh5Content, "MicrosoftGame.config"), @"<?xml version=""1.0"" encoding=""utf-8""?>
<Game configVersion=""1"">
  <Identity Name=""Microsoft.624F8B84B80"" Publisher=""CN=Microsoft"" Version=""3.600.0.0"" />
  <ExecutableList>
    <Executable Name=""DevLauncher.exe"" Id=""DevTool"" IsDevOnly=""true"" TargetDeviceFamily=""PC"" />
    <Executable Name=""ConsoleEntry.exe"" Id=""ConsoleGame"" TargetDeviceFamily=""XboxOne"" />
    <Executable Name=""ForzaHorizon5.exe"" Id=""Forzahorizon5"" TargetDeviceFamily=""PC"" />
    <Executable Name=""CrashReporter.exe"" Id=""CrashReporter"" TargetDeviceFamily=""PC"" />
  </ExecutableList>
  <ShellVisuals DefaultDisplayName=""ms-resource:DisplayName""
                Square150x150Logo=""Assets\Logo150.png""
                Square480x480Logo=""Assets\Logo480.png""
                SplashScreenImage=""Assets\Splash.png"" />
</Game>", Encoding.UTF8);

                // 游戏 2：直接位于根目录，真实 DefaultDisplayName，无 Logo480 回退 Logo150
                string hiFiRoot = Path.Combine(xboxRoot, "Hi-Fi RUSH");
                Directory.CreateDirectory(Path.Combine(hiFiRoot, "Images"));
                string hiFiLogo150 = Path.Combine(hiFiRoot, "Images", "Tile150.png");
                File.WriteAllBytes(hiFiLogo150, new byte[] { 4 });

                File.WriteAllText(Path.Combine(hiFiRoot, "MicrosoftGame.config"), @"<?xml version=""1.0"" encoding=""utf-8""?>
<Game configVersion=""1"">
  <Identity Name=""BethesdaSoftworks.ProjectHibiki"" Publisher=""CN=Bethesda"" Version=""1.0.0.0"" />
  <ExecutableList>
    <Executable Name=""Hi-Fi-RUSH.exe"" Id=""AppGame"" />
  </ExecutableList>
  <ShellVisuals DefaultDisplayName=""完美音浪 Hi-Fi RUSH""
                Square150x150Logo=""Images\Tile150.png"" />
</Game>", Encoding.UTF8);

                // 游戏 3：DefaultDisplayName 与 App.DisplayName 均不可用，回退到游戏文件夹名（而非 Content）
                string fallbackRoot = Path.Combine(xboxRoot, "Hollow Knight Silksong");
                string fallbackContent = Path.Combine(fallbackRoot, "Content");
                Directory.CreateDirectory(fallbackContent);
                File.WriteAllText(Path.Combine(fallbackContent, "MicrosoftGame.config"), @"<?xml version=""1.0"" encoding=""utf-8""?>
<Game configVersion=""1"">
  <Identity Name=""TeamCherry.Silksong"" Publisher=""CN=TeamCherry"" Version=""1.0.0.0"" />
  <ExecutableList>
    <Executable Name=""Silksong.exe"" Id=""Game"" />
  </ExecutableList>
  <ShellVisuals DefaultDisplayName=""ms-resource:AppTitle"" />
</Game>", Encoding.UTF8);

                // 损坏 XML 目录（应安全跳过）
                string corruptDir = Path.Combine(xboxRoot, "BrokenGame");
                Directory.CreateDirectory(corruptDir);
                File.WriteAllText(Path.Combine(corruptDir, "MicrosoftGame.config"), "<Game><Unclosed", Encoding.UTF8);

                // 未注册为系统包的残留目录（应跳过）
                string unregisteredDir = Path.Combine(xboxRoot, "OrphanFolder");
                Directory.CreateDirectory(unregisteredDir);
                File.WriteAllText(Path.Combine(unregisteredDir, "MicrosoftGame.config"), @"<Game>
  <Identity Name=""Unknown.Orphan"" />
  <ExecutableList><Executable Name=""Orphan.exe"" Id=""Game"" /></ExecutableList>
</Game>", Encoding.UTF8);

                var apps = new FakeInstalledAppsInspector(
                    new InstalledAppInfo("Microsoft.624F8B84B80_8wekyb3d8bbwe", fh5Content, "极限竞速：地平线 5"),
                    new InstalledAppInfo("BethesdaSoftworks.ProjectHibiki_3275kfvn8vcwc", hiFiRoot, "Ignored Store Name"),
                    new InstalledAppInfo("TeamCherry.Silksong_12345abc", Path.Combine(temp, "NonExistentRedirectPath"), "ms-resource:ManifestName")
                );

                var scanner = new XboxScanner();
                var entries = scanner.ScanEntries(new[] { xboxRoot }, apps);

                Assert.Equal(3, entries.Count);

                var fh5 = Assert.Single(entries, e => e.PackageFamilyName == "Microsoft.624F8B84B80_8wekyb3d8bbwe");
                Assert.Equal("xbox", fh5.Item.Provider);
                Assert.Equal("local", fh5.Item.SourceInstance);
                Assert.Equal("Xbox", fh5.Item.Platform);
                Assert.Equal("Microsoft.624F8B84B80_8wekyb3d8bbwe!Forzahorizon5", fh5.Item.ItemId);
                Assert.Equal("Microsoft.624F8B84B80", fh5.Item.SourceId);
                Assert.Equal("极限竞速：地平线 5", fh5.Item.Title);
                Assert.Equal("Forzahorizon5", fh5.ExecutableId);
                Assert.Equal("ForzaHorizon5.exe", fh5.ExecutableName);
                Assert.Equal(4, fh5.Executables.Count);
                Assert.Equal(Path.GetFullPath(fh5Logo480), fh5.Item.CoverPath);
                Assert.Equal(Path.GetFullPath(fh5Splash), fh5.Item.BackgroundPath);
                Assert.True(fh5.Item.IsInstalled);
                Assert.Equal(true, fh5.Item.CanStart);
                Assert.Equal(false, fh5.Item.CanInstall);

                var hiFi = Assert.Single(entries, e => e.PackageFamilyName == "BethesdaSoftworks.ProjectHibiki_3275kfvn8vcwc");
                Assert.Equal("BethesdaSoftworks.ProjectHibiki_3275kfvn8vcwc!AppGame", hiFi.Item.ItemId);
                Assert.Equal("完美音浪 Hi-Fi RUSH", hiFi.Item.Title);
                Assert.Equal(Path.GetFullPath(hiFiLogo150), hiFi.Item.CoverPath);

                // 通过 Identity/@Name 前缀匹配到系统包，且名称回退到游戏目录名（非 Content）
                var silksong = Assert.Single(entries, e => e.PackageFamilyName == "TeamCherry.Silksong_12345abc");
                Assert.Equal("TeamCherry.Silksong_12345abc!Game", silksong.Item.ItemId);
                Assert.Equal("Hollow Knight Silksong", silksong.Item.Title);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public void XboxScanner_BlocksRelativeAssetTraversalOutsideGameRoot()
        {
            string temp = CreateTempDir("xbox-bounds");
            try
            {
                string xboxRoot = Path.Combine(temp, "XboxGames");
                string gameRoot = Path.Combine(xboxRoot, "SafeGame");
                string gameContent = Path.Combine(gameRoot, "Content");
                Directory.CreateDirectory(Path.Combine(gameContent, "Assets"));

                // 在游戏根目录之外放置真实存在的敏感文件
                string outsideSecret = Path.Combine(xboxRoot, "secret.png");
                string parentSecret = Path.Combine(temp, "secret.png");
                File.WriteAllBytes(outsideSecret, new byte[] { 9, 9, 9 });
                File.WriteAllBytes(parentSecret, new byte[] { 8, 8, 8 });

                // 在游戏根目录内放置合法次级 Logo
                string validLogo = Path.Combine(gameContent, "Assets", "ValidLogo.png");
                File.WriteAllBytes(validLogo, new byte[] { 1, 2, 3 });

                File.WriteAllText(Path.Combine(gameContent, "MicrosoftGame.config"), @"<?xml version=""1.0"" encoding=""utf-8""?>
<Game configVersion=""1"">
  <Identity Name=""Contoso.SafeGame"" Publisher=""CN=Contoso"" Version=""1.0.0.0"" />
  <ExecutableList>
    <Executable Name=""SafeGame.exe"" Id=""Game"" TargetDeviceFamily=""PC"" />
  </ExecutableList>
  <ShellVisuals DefaultDisplayName=""Safe Game""
                Square480x480Logo=""..\..\secret.png""
                Square150x150Logo=""Assets\ValidLogo.png""
                SplashScreenImage=""../../../secret.png"" />
</Game>", Encoding.UTF8);

                var apps = new FakeInstalledAppsInspector(
                    new InstalledAppInfo("Contoso.SafeGame_12345abc", gameRoot, "Safe Game"));

                var entries = new XboxScanner().ScanEntries(new[] { xboxRoot }, apps);
                var entry = Assert.Single(entries);
                Assert.Equal(Path.GetFullPath(validLogo), entry.Item.CoverPath);
                Assert.Null(entry.Item.BackgroundPath);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        // =========================================================================
        // C2.4: LocalCatalogStore
        // =========================================================================

        [Fact]
        public void LocalCatalogStore_AtomicWriteBackupMutationsAndReload()
        {
            string temp = CreateTempDir("catalog-store");
            try
            {
                var store = new LocalCatalogStore(temp);
                Assert.Equal(Path.Combine(temp, "standalone", "catalog.json"), store.FilePath);

                // 初始文件不存在
                var initial = store.Load();
                Assert.Equal(CatalogData.CurrentSchema, initial.Schema);
                Assert.Empty(initial.ManualGames);
                Assert.Empty(initial.Overrides);
                Assert.Empty(initial.RemoteSteamGames);
                Assert.Null(store.LastDiagnostic);

                // 首次写入：生成 catalog.json，无 .bak 且无残留 .tmp
                string gameKey = LocalCatalogStore.BuildKey("steam", "local", "2358720");
                store.SetFavorite(gameKey, true);

                Assert.True(File.Exists(store.FilePath));
                Assert.False(File.Exists(store.FilePath + ".bak"));
                Assert.Empty(Directory.GetFiles(Path.GetDirectoryName(store.FilePath), "*.tmp"));

                string firstPayload = File.ReadAllText(store.FilePath, Encoding.UTF8);

                // 二次写入：生成 .bak 保存上一次内容
                store.SetHidden(gameKey, true);
                Assert.True(File.Exists(store.FilePath + ".bak"));
                Assert.Equal(firstPayload, File.ReadAllText(store.FilePath + ".bak", Encoding.UTF8));
                Assert.Empty(Directory.GetFiles(Path.GetDirectoryName(store.FilePath), "*.tmp"));

                // 游玩时长累加与最近游玩时间保留较新值
                var t1 = new DateTime(2026, 5, 1, 10, 0, 0, DateTimeKind.Utc);
                var t2 = new DateTime(2026, 5, 2, 12, 30, 0, DateTimeKind.Utc);
                var tEarlier = new DateTime(2026, 4, 30, 8, 0, 0, DateTimeKind.Utc);
                store.RecordSession(gameKey, 1800UL, t1);
                store.RecordSession(gameKey, 900UL, t2);
                store.RecordSession(gameKey, 300UL, tEarlier);

                // 手动游戏增删
                var added1 = store.AddManualGame(new ManualGameEntry
                {
                    Title = "本地独立游戏",
                    ExecutablePath = @"C:\Games\Indie\indie.exe",
                    Arguments = "--fullscreen",
                    WorkingDirectory = @"C:\Games\Indie"
                });
                var added2 = store.AddManualGame(new ManualGameEntry
                {
                    Id = "custom-2",
                    Title = "待删除游戏",
                    ExecutablePath = @"C:\Games\Remove\game.exe"
                });
                Assert.False(string.IsNullOrWhiteSpace(added1.Id));
                Assert.True(store.RemoveManualGame("custom-2"));
                Assert.False(store.RemoveManualGame("non-existent"));

                // 缓存 Steam 远端库
                store.UpdateRemoteSteamCache(new[]
                {
                    new RemoteSteamGame { AppId = "620", Name = "Portal 2", PlaytimeSeconds = 3600UL, LastPlayedUtc = t2 }
                });

                // 显式 Save 正常工作
                store.Save();

                // 使用全新实例从磁盘重新加载校验完整往返
                var freshStore = new LocalCatalogStore(temp);
                var reloaded = freshStore.Load();
                Assert.Null(freshStore.LastDiagnostic);
                Assert.Equal(CatalogData.CurrentSchema, reloaded.Schema);

                Assert.True(reloaded.Overrides.TryGetValue(gameKey, out var ov));
                Assert.True(ov.Favorite);
                Assert.True(ov.Hidden);
                Assert.Equal(3000UL, ov.PlaytimeSeconds);
                Assert.Equal(t2, ov.LastActivityUtc);

                var manual = Assert.Single(reloaded.ManualGames);
                Assert.Equal(added1.Id, manual.Id);
                Assert.Equal("本地独立游戏", manual.Title);
                Assert.Equal("--fullscreen", manual.Arguments);

                var cached = Assert.Single(reloaded.RemoteSteamGames);
                Assert.Equal("620", cached.AppId);
                Assert.Equal("Portal 2", cached.Name);
                Assert.Equal(3600UL, cached.PlaytimeSeconds);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Theory]
        [InlineData("{broken json")]
        [InlineData("[]")]
        [InlineData("null")]
        [InlineData("{}")]
        [InlineData("{\"schema\":0}")]
        [InlineData("{\"schema\":99}")]
        public void LocalCatalogStore_CorruptOrUnsupportedJson_FallsBackSafelyWithDiagnostic(string invalidPayload)
        {
            string temp = CreateTempDir("catalog-corrupt");
            try
            {
                string path = LocalCatalogStore.GetPath(temp);
                Directory.CreateDirectory(Path.GetDirectoryName(path));
                File.WriteAllText(path, invalidPayload, Encoding.UTF8);

                var store = new LocalCatalogStore(temp);
                var loaded = store.Load();

                Assert.False(string.IsNullOrWhiteSpace(store.LastDiagnostic));
                Assert.Equal(CatalogData.CurrentSchema, loaded.Schema);
                Assert.Empty(loaded.ManualGames);
                Assert.Empty(loaded.Overrides);
                Assert.Empty(loaded.RemoteSteamGames);

                // 回退不破坏原坏文件
                Assert.Equal(invalidPayload, File.ReadAllText(path, Encoding.UTF8));
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public async Task LocalCatalogStore_ConcurrentUpdates_RemainThreadSafe()
        {
            string temp = CreateTempDir("catalog-concurrent");
            try
            {
                var store = new LocalCatalogStore(temp);
                string key = LocalCatalogStore.BuildKey("steam", "local", "620");
                var now = DateTime.UtcNow;

                var tasks = Enumerable.Range(0, 12).Select(i => Task.Run(() =>
                {
                    store.RecordSession(key, 10UL, now.AddSeconds(i));
                    store.SetFavorite(key, i % 2 == 0);
                })).ToArray();

                await Task.WhenAll(tasks);

                var reloaded = new LocalCatalogStore(temp).Load();
                Assert.Equal(120UL, reloaded.Overrides[key].PlaytimeSeconds);
                Assert.Empty(Directory.GetFiles(Path.GetDirectoryName(store.FilePath), "*.tmp"));
            }
            finally
            {
                TryDelete(temp);
            }
        }
    }
}
