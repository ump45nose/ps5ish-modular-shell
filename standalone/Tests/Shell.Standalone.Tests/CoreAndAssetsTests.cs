using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using LocalAssets;
using ModularShell;
using Xunit;

namespace Shell.Standalone.Tests
{
    public sealed class CoreAndAssetsTests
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
            try { if (Directory.Exists(path)) Directory.Delete(path, true); } catch { }
        }

        // --- C1.2: ModuleLoader & MediaPreview ---

        public sealed class SlowTimeoutModule : IModule
        {
            public static volatile int InitializedCount;
            public static volatile int DisposedCount;
            public void Initialize()
            {
                Interlocked.Increment(ref InitializedCount);
                Thread.Sleep(250);
            }
            public IEnumerable<Contribution> GetSections() { yield return new Contribution { Title = "late" }; }
            public void Dispose() { Interlocked.Increment(ref DisposedCount); }
        }

        [Fact]
        public async Task ModuleLoader_LoadsDemoAndLocalAssets_AndSupportsSafeMode()
        {
            string repo = FindRepoRoot();
            string temp = CreateTempDir("loader-plugins");
            string pluginsRoot = Path.Combine(temp, "plugins");
            string userData = Path.Combine(temp, "data");
            Directory.CreateDirectory(userData);
            try
            {
                string demoDir = Path.Combine(pluginsRoot, "Demo");
                Directory.CreateDirectory(demoDir);
                File.Copy(typeof(Demo.Module).Assembly.Location, Path.Combine(demoDir, "Demo.dll"));
                File.Copy(Path.Combine(repo, "plugins", "Demo", "plugin.json"), Path.Combine(demoDir, "plugin.json"));

                string assetsDir = Path.Combine(pluginsRoot, "LocalAssets");
                Directory.CreateDirectory(assetsDir);
                File.Copy(typeof(LocalAssets.Module).Assembly.Location, Path.Combine(assetsDir, "LocalAssets.dll"));
                File.Copy(Path.Combine(repo, "plugins", "LocalAssets", "plugin.json"), Path.Combine(assetsDir, "plugin.json"));

                using (var loader = new ModuleLoader())
                {
                    await loader.LoadAsync(pluginsRoot, false, CancellationToken.None, 2000, new ModuleContext { UserDataRoot = userData });
                    Assert.Single(loader.Sections);
                    Assert.Equal("独立外挂已连接", loader.Sections[0].Title);
                    var assets = loader.GetCapability<IAssetProvider>();
                    Assert.NotNull(assets);
                    Assert.IsAssignableFrom<IAutomaticAssets>(assets);
                    var diagnostics = loader.GetDiagnostics();
                    Assert.Contains(diagnostics, d => d.StartsWith("demo.home：已启用", StringComparison.Ordinal));
                    Assert.Contains(diagnostics, d => d.StartsWith("assets.local：已启用", StringComparison.Ordinal));
                }

                using (var safeLoader = new ModuleLoader())
                {
                    await safeLoader.LoadAsync(pluginsRoot, true, CancellationToken.None, 2000, new ModuleContext { UserDataRoot = userData });
                    Assert.Empty(safeLoader.Sections);
                    Assert.Null(safeLoader.GetCapability<IAssetProvider>());
                }
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public async Task ModuleLoader_IsolatesCorruptManifestsAndSlowTimeout()
        {
            string repo = FindRepoRoot();
            string temp = CreateTempDir("loader-corrupt");
            string pluginsRoot = Path.Combine(temp, "plugins");
            try
            {
                // 3 种损坏清单 + 1 个正常 Demo 插件
                Directory.CreateDirectory(Path.Combine(pluginsRoot, "bad-json"));
                File.WriteAllText(Path.Combine(pluginsRoot, "bad-json", "plugin.json"), "{broken");

                Directory.CreateDirectory(Path.Combine(pluginsRoot, "bad-schema"));
                File.WriteAllText(Path.Combine(pluginsRoot, "bad-schema", "plugin.json"), "{\"schema\":99,\"hostContract\":1}");

                Directory.CreateDirectory(Path.Combine(pluginsRoot, "bad-path"));
                File.WriteAllText(Path.Combine(pluginsRoot, "bad-path", "plugin.json"),
                    "{\"schema\":2,\"hostContract\":1,\"id\":\"bad.path\",\"version\":\"1.0.0\",\"enabled\":true,\"entry\":\"../Demo.dll\",\"type\":\"Demo.Module\",\"capabilities\":[],\"dependencies\":[]}");

                string demoDir = Path.Combine(pluginsRoot, "Demo");
                Directory.CreateDirectory(demoDir);
                File.Copy(typeof(Demo.Module).Assembly.Location, Path.Combine(demoDir, "Demo.dll"));
                File.Copy(Path.Combine(repo, "plugins", "Demo", "plugin.json"), Path.Combine(demoDir, "plugin.json"));

                using (var loader = new ModuleLoader())
                {
                    await loader.LoadAsync(pluginsRoot, false, CancellationToken.None, 2000);
                    Assert.Single(loader.Sections);
                    var diagnostics = loader.GetDiagnostics();
                    Assert.Contains(diagnostics, d => d.StartsWith("bad-json：", StringComparison.Ordinal));
                    Assert.Contains(diagnostics, d => d.StartsWith("bad-schema：", StringComparison.Ordinal));
                    Assert.Contains(diagnostics, d => d.StartsWith("bad-path：", StringComparison.Ordinal));
                    Assert.Contains(diagnostics, d => d.StartsWith("demo.home：已启用", StringComparison.Ordinal));
                }

                // 超时隔离与迟到释放
                string slowRoot = Path.Combine(temp, "slow-plugins");
                string slowDir = Path.Combine(slowRoot, "slow");
                Directory.CreateDirectory(slowDir);
                string testDll = typeof(CoreAndAssetsTests).Assembly.Location;
                File.Copy(testDll, Path.Combine(slowDir, "SlowFixture.dll"));
                File.WriteAllText(Path.Combine(slowDir, "plugin.json"),
                    "{\"schema\":2,\"hostContract\":1,\"id\":\"slow.test\",\"version\":\"1.0.0\",\"enabled\":true,\"entry\":\"SlowFixture.dll\",\"type\":\"" + typeof(SlowTimeoutModule).FullName + "\",\"capabilities\":[],\"dependencies\":[]}");

                int beforeInit = SlowTimeoutModule.InitializedCount;
                int before = SlowTimeoutModule.DisposedCount;
                using (var loader = new ModuleLoader())
                {
                    await loader.LoadAsync(slowRoot, false, CancellationToken.None, timeoutMs: 40);
                    Assert.Empty(loader.Sections);
                    Assert.Contains(loader.GetDiagnostics(), d => d.Contains("超时", StringComparison.Ordinal));
                    var deadline = DateTime.UtcNow.AddSeconds(3);
                    while (SlowTimeoutModule.DisposedCount <= before && DateTime.UtcNow < deadline)
                    {
                        await Task.Delay(25);
                    }
                    Assert.Empty(loader.Sections);
                    Assert.True(
                        SlowTimeoutModule.DisposedCount > before,
                        $"Expected late dispose after timeout. initDelta={SlowTimeoutModule.InitializedCount - beforeInit}, disposeDelta={SlowTimeoutModule.DisposedCount - before}");
                }
            }
            finally
            {
                TryDelete(temp);
            }
        }

        private sealed class FakeMusicSession : IMusicSession
        {
            public string Path { get; }
            public bool Playing { get; private set; }
            public double Volume { get; private set; }
            public bool Disposed { get; private set; }
            public FakeMusicSession(string path) { Path = path; }
            public void Play() { Playing = true; }
            public void SetVolume(double volume) { Volume = volume; }
            public void Dispose() { Disposed = true; Playing = false; Volume = 0; }
        }

        private sealed class FakeMusicBackend : IMusicBackend
        {
            private readonly int delayMs;
            private readonly bool ignoreCancel;
            public readonly ConcurrentBag<FakeMusicSession> Created = new ConcurrentBag<FakeMusicSession>();
            public FakeMusicBackend(int delayMs = 10, bool ignoreCancel = false) { this.delayMs = delayMs; this.ignoreCancel = ignoreCancel; }
            public async Task<IMusicSession> PrepareAsync(string path, CancellationToken token)
            {
                if (ignoreCancel) await Task.Delay(delayMs);
                else await Task.Delay(delayMs, token);
                var session = new FakeMusicSession(path);
                Created.Add(session);
                return session;
            }
        }

        private sealed class FakeVideoSession : IVideoSession
        {
            public string Path { get; }
            public int Width => 1920;
            public int Height => 1080;
            public bool Ended => false;
            public double Volume { get; private set; }
            public bool Disposed { get; private set; }
            public FakeVideoSession(string path) { Path = path; }
            public bool CopyFrame(byte[] destination, ref long version) => false;
            public void SetVolume(double volume) { Volume = volume; }
            public void SetPaused(bool paused) { }
            public void Dispose() { Disposed = true; Volume = 0; }
        }

        private sealed class FakeVideoBackend : IVideoBackend
        {
            private readonly int delayMs;
            public readonly ConcurrentBag<FakeVideoSession> Created = new ConcurrentBag<FakeVideoSession>();
            public FakeVideoBackend(int delayMs = 15) { this.delayMs = delayMs; }
            public async Task<IVideoSession> PrepareAsync(string path, CancellationToken token)
            {
                await Task.Delay(delayMs, token);
                var session = new FakeVideoSession(path);
                Created.Add(session);
                return session;
            }
        }

        [Fact]
        public async Task MediaPreview_RapidSwitchAndCancel_PreventsAudioBleed()
        {
            var musicBackend = new FakeMusicBackend(delayMs: 15);
            var videoBackend = new FakeVideoBackend(delayMs: 20);
            var presented = new List<IVideoSession>();

            using (var preview = new MediaPreview())
            {
                var tasks = new List<Task>();
                for (int i = 0; i < 20; i++)
                {
                    var req = new PreviewRequest
                    {
                        MusicPath = $"track-{i}.mp3",
                        VideoPath = $"video-{i}.mp4",
                        MusicVolume = 0.4,
                        VideoVolume = 0.6,
                        AutoVideo = true
                    };
                    tasks.Add(preview.SelectAsync(musicBackend, videoBackend, req, s => { if (s != null) presented.Add(s); }, musicDwell: 25, videoDwell: 45));
                }
                await Task.WhenAll(tasks);

                Assert.Equal("track-19.mp3", preview.ActiveMusicPath);
                var liveMusic = musicBackend.Created.Where(s => !s.Disposed).ToList();
                Assert.Single(liveMusic);
                Assert.Equal("track-19.mp3", liveMusic[0].Path);
                Assert.True(liveMusic[0].Playing);

                var liveVideo = videoBackend.Created.Where(s => !s.Disposed).ToList();
                Assert.Single(liveVideo);
                Assert.Equal("video-19.mp4", liveVideo[0].Path);

                preview.Cancel();
                Assert.Null(preview.ActiveMusicPath);
                Assert.All(musicBackend.Created, s => Assert.True(s.Disposed));
                Assert.All(videoBackend.Created, s => Assert.True(s.Disposed));
            }

            // 后端忽略取消令牌时，迟到会话也必须被立即释放防串音
            var stubbornMusic = new FakeMusicBackend(delayMs: 60, ignoreCancel: true);
            using (var preview = new MediaPreview())
            {
                var pending = preview.SelectAsync(stubbornMusic, null, new PreviewRequest { MusicPath = "late.mp3", AutoVideo = false }, _ => { }, musicDwell: 1, videoDwell: 10);
                await Task.Delay(15);
                preview.Cancel();
                await pending;
                Assert.Null(preview.ActiveMusicPath);
                Assert.All(stubbornMusic.Created, s => Assert.True(s.Disposed));
            }
        }

        // --- C1.3: LocalAssets .NET 8 JSON, Image Header Probe, and Provider Filtering ---

        [Fact]
        public void LocalAssets_Net8Json_ReadsWritesPublicFieldsAndDynamicMaps()
        {
            string temp = CreateTempDir("assets-json");
            try
            {
                string statePath = Path.Combine(temp, "state-v1.json");
                var fallback = MediaFiles.Read(statePath, new AutomaticState { preferredLanguage = "en" });
                Assert.Equal("en", fallback.preferredLanguage);

                var state = new AutomaticState
                {
                    schema = 1,
                    enabled = true,
                    preferredLanguage = "ja",
                    games = new List<AutomaticGame>
                    {
                        new AutomaticGame
                        {
                            key = "5:steam5:local3:730",
                            title = "反恐精英 2",
                            status = "已检查",
                            locked = true,
                            attempted = 123456789L,
                            files = new List<MediaRecord>
                            {
                                new MediaRecord
                                {
                                    path = "/tmp/bg.png",
                                    kind = "background",
                                    width = 3840,
                                    height = 2160,
                                    bytes = 4096,
                                    status = "accepted",
                                    language = "zh-Hans"
                                }
                            }
                        }
                    }
                };

                MediaFiles.Save(statePath, state);
                Assert.True(File.Exists(statePath));
                var loaded = MediaFiles.Read(statePath, new AutomaticState());
                Assert.Equal(1, loaded.schema);
                Assert.Equal("ja", loaded.preferredLanguage);
                Assert.Single(loaded.games);
                Assert.Equal("反恐精英 2", loaded.games[0].title);
                Assert.True(loaded.games[0].locked);
                Assert.Single(loaded.games[0].files);
                Assert.Equal(3840, loaded.games[0].files[0].width);
                Assert.Equal(4, loaded.games[0].files[0].Rank);

                // 二次写入保留 .bak 备份
                loaded.preferredLanguage = "zh-Hans";
                MediaFiles.Save(statePath, loaded);
                Assert.True(File.Exists(statePath + ".bak"));

                // 动态字典/数组解析、修改并回写（模拟 SetLocked 保留自定义字段）
                string indexPath = Path.Combine(temp, "assets.json");
                File.WriteAllText(indexPath, "{\"schema\":1,\"items\":[{\"provider\":\"steam\",\"sourceInstance\":\"local\",\"itemId\":\"620\",\"locked\":true,\"width\":3840,\"customNote\":\"保留\"}]}");
                var dynamicObj = MediaFiles.Json().DeserializeObject(File.ReadAllText(indexPath));
                var items = MediaFiles.Items(MediaFiles.Get(dynamicObj, "items")).ToArray();
                Assert.Single(items);
                Assert.Equal("steam", MediaFiles.Text(items[0], "provider"));
                Assert.Equal(3840L, MediaFiles.Number(items[0], "width"));
                ((Dictionary<string, object>)items[0])["locked"] = false;
                MediaFiles.Save(indexPath, dynamicObj);
                string savedJson = File.ReadAllText(indexPath);
                Assert.Contains("\"locked\":false", savedJson);
                Assert.Contains("保留", savedJson);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public void LocalAssets_ImageHeaderProbe_SupportsPngBmpJpegWebpAndRejectsCorrupt()
        {
            string temp = CreateTempDir("assets-images");
            try
            {
                // 真实 PNG 头（含伪 .mp4 扩展名）
                string png4k = Path.Combine(temp, "disguised.mp4");
                File.WriteAllBytes(png4k, BuildPng(3840, 2160));
                var pngRec = MediaFiles.Probe(png4k, "background", temp, CancellationToken.None);
                Assert.Equal(3840, pngRec.width);
                Assert.Equal(2160, pngRec.height);
                Assert.Equal("accepted", pngRec.status);
                Assert.Equal(4, pngRec.Rank);
                Assert.False(string.IsNullOrEmpty(pngRec.sha256));

                // 真实 BMP（正高 1920x1080 与负高 top-down 2560x1440 及低清 1920x620）
                string bmp1080 = Path.Combine(temp, "ok.bmp");
                File.WriteAllBytes(bmp1080, BuildBmp(1920, 1080));
                var bmpRec = MediaFiles.Probe(bmp1080, "background", temp, CancellationToken.None);
                Assert.Equal(1920, bmpRec.width);
                Assert.Equal(1080, bmpRec.height);
                Assert.Equal("accepted", bmpRec.status);

                string bmpTopDown = Path.Combine(temp, "topdown.bmp");
                File.WriteAllBytes(bmpTopDown, BuildBmp(2560, -1440));
                var bmpTdRec = MediaFiles.Probe(bmpTopDown, "background", temp, CancellationToken.None);
                Assert.Equal(2560, bmpTdRec.width);
                Assert.Equal(1440, bmpTdRec.height);
                Assert.Equal("accepted", bmpTdRec.status);

                string bmpLow = Path.Combine(temp, "low.bmp");
                File.WriteAllBytes(bmpLow, BuildBmp(1920, 620));
                var bmpLowRec = MediaFiles.Probe(bmpLow, "background", temp, CancellationToken.None);
                Assert.Equal("low_quality", bmpLowRec.status);

                // JPEG SOF0
                string jpeg = Path.Combine(temp, "art.jpg");
                File.WriteAllBytes(jpeg, BuildJpeg(2560, 1440));
                var jpegRec = MediaFiles.Probe(jpeg, "background", temp, CancellationToken.None);
                Assert.Equal(2560, jpegRec.width);
                Assert.Equal(1440, jpegRec.height);
                Assert.Equal("accepted", jpegRec.status);

                // WebP VP8 / VP8L / VP8X
                string vp8 = Path.Combine(temp, "lossy.webp");
                File.WriteAllBytes(vp8, BuildWebpVp8(1920, 1080));
                var vp8Rec = MediaFiles.Probe(vp8, "background", temp, CancellationToken.None);
                Assert.Equal(1920, vp8Rec.width);
                Assert.Equal(1080, vp8Rec.height);
                Assert.Equal("accepted", vp8Rec.status);

                string vp8l = Path.Combine(temp, "lossless.webp");
                File.WriteAllBytes(vp8l, BuildWebpVp8L(3840, 2160));
                var vp8lRec = MediaFiles.Probe(vp8l, "background", temp, CancellationToken.None);
                Assert.Equal(3840, vp8lRec.width);
                Assert.Equal(2160, vp8lRec.height);
                Assert.Equal("accepted", vp8lRec.status);

                string vp8x = Path.Combine(temp, "extended.webp");
                File.WriteAllBytes(vp8x, BuildWebpVp8X(2560, 1440));
                var vp8xRec = MediaFiles.Probe(vp8x, "background", temp, CancellationToken.None);
                Assert.Equal(2560, vp8xRec.width);
                Assert.Equal(1440, vp8xRec.height);
                Assert.Equal("accepted", vp8xRec.status);

                // 损坏文件必须抛出异常
                string corrupt = Path.Combine(temp, "broken.png");
                File.WriteAllText(corrupt, "not a real image");
                Assert.Throws<InvalidDataException>(() => MediaFiles.Probe(corrupt, "background", temp, CancellationToken.None));
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public async Task LocalAssets_AcceptsGameProviders_AndExcludesShellAndEmby()
        {
            foreach (string allowed in new[] { "playnite", "steam", "epic", "xbox", "local" })
                Assert.True(LocalAssets.Module.IsGameProvider(allowed), $"应接受提供者 {allowed}");
            foreach (string denied in new[] { "shell", "emby", "", null })
                Assert.False(LocalAssets.Module.IsGameProvider(denied), $"应排除提供者 {denied ?? "<null>"}");

            string temp = CreateTempDir("assets-providers");
            var seen = new ConcurrentDictionary<string, bool>(StringComparer.OrdinalIgnoreCase);
            try
            {
                using (var module = new LocalAssets.Module((item, token) => { seen[item.Provider + ":" + item.ItemId] = true; }))
                {
                    module.Configure(new ModuleContext { UserDataRoot = temp });
                    module.Initialize();

                    var items = new[]
                    {
                        new GameItem { Provider = "steam", SourceInstance = "local", ItemId = "620", Title = "Portal 2", IsInstalled = true },
                        new GameItem { Provider = "epic", SourceInstance = "local", ItemId = "epic-1", Title = "Control", IsInstalled = true },
                        new GameItem { Provider = "xbox", SourceInstance = "local", ItemId = "xbox-1", Title = "Forza", IsInstalled = true },
                        new GameItem { Provider = "local", SourceInstance = "local", ItemId = "local-1", Title = "Custom Game", IsInstalled = true },
                        new GameItem { Provider = "shell", SourceInstance = "local", ItemId = "nav-1", Title = "Settings", IsInstalled = true },
                        new GameItem { Provider = "emby", SourceInstance = "srv-1", ItemId = "mov-1", Title = "Movie", IsInstalled = true },
                    };

                    module.Synchronize(items);
                    foreach (var excluded in items.Where(i => i.Provider == "shell" || i.Provider == "emby"))
                        module.Request(excluded, true);

                    var deadline = DateTime.UtcNow.AddSeconds(5);
                    while (seen.Count < 4 && DateTime.UtcNow < deadline)
                        await Task.Delay(25);
                    await Task.Delay(120);

                    Assert.True(seen.ContainsKey("steam:620"));
                    Assert.True(seen.ContainsKey("epic:epic-1"));
                    Assert.True(seen.ContainsKey("xbox:xbox-1"));
                    Assert.True(seen.ContainsKey("local:local-1"));
                    Assert.False(seen.ContainsKey("shell:nav-1"));
                    Assert.False(seen.ContainsKey("emby:mov-1"));
                }
            }
            finally
            {
                TryDelete(temp);
            }
        }

        // --- 最小真实图像二进制构造工具 ---

        private static byte[] BuildPng(int width, int height)
        {
            var data = new byte[33];
            // PNG 签名
            byte[] sig = { 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A };
            Buffer.BlockCopy(sig, 0, data, 0, 8);
            // IHDR 长度 = 13
            data[11] = 13;
            // IHDR
            data[12] = (byte)'I'; data[13] = (byte)'H'; data[14] = (byte)'D'; data[15] = (byte)'R';
            // 宽 / 高 (大端)
            WriteUInt32BE(data, 16, (uint)width);
            WriteUInt32BE(data, 20, (uint)height);
            data[24] = 8; // bit depth
            data[25] = 2; // color type RGB
            return data;
        }

        private static byte[] BuildBmp(int width, int height)
        {
            var data = new byte[54];
            data[0] = (byte)'B'; data[1] = (byte)'M';
            WriteUInt32LE(data, 2, 54);
            WriteUInt32LE(data, 10, 54);
            WriteUInt32LE(data, 14, 40); // BITMAPINFOHEADER
            WriteUInt32LE(data, 18, unchecked((uint)width));
            WriteUInt32LE(data, 22, unchecked((uint)height));
            data[26] = 1; // planes
            data[28] = 24; // bpp
            return data;
        }

        private static byte[] BuildJpeg(int width, int height)
        {
            return new byte[]
            {
                0xFF, 0xD8, // SOI
                0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, // APP0 (len 4)
                0xFF, 0xC0, 0x00, 0x0B, 0x08, // SOF0, len 11, precision 8
                (byte)(height >> 8), (byte)(height & 0xFF),
                (byte)(width >> 8), (byte)(width & 0xFF),
                0x01, 0x01, 0x11, 0x00,
                0xFF, 0xD9 // EOI
            };
        }

        private static byte[] BuildWebpVp8(int width, int height)
        {
            var data = new byte[30];
            Encoding.ASCII.GetBytes("RIFF").CopyTo(data, 0);
            WriteUInt32LE(data, 4, 22);
            Encoding.ASCII.GetBytes("WEBP").CopyTo(data, 8);
            Encoding.ASCII.GetBytes("VP8 ").CopyTo(data, 12);
            WriteUInt32LE(data, 16, 10);
            data[20] = 0x10; // bit 0 == 0 -> keyframe
            data[23] = 0x9D; data[24] = 0x01; data[25] = 0x2A;
            data[26] = (byte)(width & 0xFF); data[27] = (byte)((width >> 8) & 0x3F);
            data[28] = (byte)(height & 0xFF); data[29] = (byte)((height >> 8) & 0x3F);
            return data;
        }

        private static byte[] BuildWebpVp8L(int width, int height)
        {
            var data = new byte[25];
            Encoding.ASCII.GetBytes("RIFF").CopyTo(data, 0);
            WriteUInt32LE(data, 4, 17);
            Encoding.ASCII.GetBytes("WEBP").CopyTo(data, 8);
            Encoding.ASCII.GetBytes("VP8L").CopyTo(data, 12);
            WriteUInt32LE(data, 16, 5);
            data[20] = 0x2F;
            uint bits = ((uint)(width - 1) & 0x3FFF) | (((uint)(height - 1) & 0x3FFF) << 14);
            WriteUInt32LE(data, 21, bits);
            return data;
        }

        private static byte[] BuildWebpVp8X(int width, int height)
        {
            var data = new byte[30];
            Encoding.ASCII.GetBytes("RIFF").CopyTo(data, 0);
            WriteUInt32LE(data, 4, 22);
            Encoding.ASCII.GetBytes("WEBP").CopyTo(data, 8);
            Encoding.ASCII.GetBytes("VP8X").CopyTo(data, 12);
            WriteUInt32LE(data, 16, 10);
            int w = width - 1, h = height - 1;
            data[24] = (byte)(w & 0xFF); data[25] = (byte)((w >> 8) & 0xFF); data[26] = (byte)((w >> 16) & 0xFF);
            data[27] = (byte)(h & 0xFF); data[28] = (byte)((h >> 8) & 0xFF); data[29] = (byte)((h >> 16) & 0xFF);
            return data;
        }

        private static void WriteUInt32BE(byte[] b, int o, uint v)
        {
            b[o] = (byte)(v >> 24); b[o + 1] = (byte)(v >> 16); b[o + 2] = (byte)(v >> 8); b[o + 3] = (byte)v;
        }

        private static void WriteUInt32LE(byte[] b, int o, uint v)
        {
            b[o] = (byte)v; b[o + 1] = (byte)(v >> 8); b[o + 2] = (byte)(v >> 16); b[o + 3] = (byte)(v >> 24);
        }
    }
}
