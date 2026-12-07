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
    public sealed class TrophyServiceTests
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

        private static GameItem MakeSteamGame(string appId = "1091500", string? sourceId = null, string? provider = "steam", string? platform = "Steam")
        {
            return new GameItem
            {
                Provider = provider,
                SourceInstance = "local",
                ItemId = appId,
                SourceId = sourceId ?? appId,
                Platform = platform,
                Title = "Cyberpunk 2077"
            };
        }

        private sealed class FakeClock
        {
            public DateTime UtcNow { get; set; } = new DateTime(2026, 11, 27, 12, 0, 0, DateTimeKind.Utc);
            public void Advance(TimeSpan delta) => UtcNow = UtcNow.Add(delta);
        }

        private sealed class StubHttpHandler : HttpMessageHandler
        {
            private readonly Func<HttpRequestMessage, CancellationToken, Task<HttpResponseMessage>> responder;
            public List<Uri> RequestedUris { get; } = new List<Uri>();

            public StubHttpHandler(Func<HttpRequestMessage, CancellationToken, Task<HttpResponseMessage>> responder)
            {
                this.responder = responder;
            }

            public StubHttpHandler(Func<HttpRequestMessage, HttpResponseMessage> syncResponder)
                : this((req, ct) =>
                {
                    ct.ThrowIfCancellationRequested();
                    return Task.FromResult(syncResponder(req));
                })
            {
            }

            protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
            {
                lock (RequestedUris)
                {
                    if (request.RequestUri != null)
                        RequestedUris.Add(request.RequestUri);
                }
                return responder(request, cancellationToken);
            }
        }

        private static HttpResponseMessage JsonOk(string json)
        {
            return new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent(json, Encoding.UTF8, "application/json")
            };
        }

        private static HttpResponseMessage Status(HttpStatusCode code, string body = "")
        {
            return new HttpResponseMessage(code)
            {
                Content = new StringContent(body, Encoding.UTF8, "text/plain")
            };
        }

        // --- CanProvide ---

        [Fact]
        public void CanProvide_ValidatesPlatformAppIdCredentialsAndLocalCache()
        {
            string temp = CreateTempDir("trophy-can-provide");
            try
            {
                string? apiKey = "TEST-KEY";
                string? steamId = "76561198000000001";
                using var service = new SteamTrophyService(() => (apiKey, steamId), temp);

                Assert.True(service.CanProvide(MakeSteamGame("730")));
                Assert.True(service.CanProvide(MakeSteamGame("steam-custom", sourceId: "570", provider: "playnite", platform: "Steam")));
                Assert.False(service.CanProvide(null));
                Assert.False(service.CanProvide(new GameItem { Provider = "epic", Platform = "Epic", ItemId = "730", SourceId = "730" }));
                Assert.False(service.CanProvide(MakeSteamGame("not-a-number", sourceId: "0")));
                Assert.False(service.CanProvide(MakeSteamGame(Guid.NewGuid().ToString(), sourceId: Guid.NewGuid().ToString())));

                // 无凭据且无缓存 -> false
                apiKey = "";
                Assert.False(service.CanProvide(MakeSteamGame("730")));

                // 本地已有该游戏缓存文件 -> true
                string cachePath = service.GetCachePath(730);
                Directory.CreateDirectory(Path.GetDirectoryName(cachePath)!);
                File.WriteAllText(cachePath, "{}", Encoding.UTF8);
                Assert.True(service.CanProvide(MakeSteamGame("730")));
            }
            finally
            {
                TryDelete(temp);
            }
        }

        // --- Three-API Fetch, Merge, Rarity Tiers & Hidden Flags ---

        [Fact]
        public async Task GetTrophiesAsync_MergesThreeSteamApisClassifiesRarityAndPreservesHidden()
        {
            string temp = CreateTempDir("trophy-merge");
            try
            {
                var clock = new FakeClock();
                var handler = new StubHttpHandler(req =>
                {
                    string url = req.RequestUri!.AbsoluteUri;
                    if (url.Contains("GetPlayerAchievements"))
                    {
                        Assert.Contains("appid=1091500", url);
                        Assert.Contains("key=MYKEY", url);
                        Assert.Contains("steamid=76561198012345678", url);
                        Assert.Contains("l=schinese", url);
                        return JsonOk(@"{
                            ""playerstats"": {
                                ""steamID"": ""76561198012345678"",
                                ""gameName"": ""Cyberpunk 2077"",
                                ""success"": true,
                                ""achievements"": [
                                    { ""apiname"": ""ACH_GOLD"", ""achieved"": 1, ""unlocktime"": 1700000000 },
                                    { ""apiname"": ""ACH_SILVER"", ""achieved"": 1, ""unlocktime"": 1700003600 },
                                    { ""apiname"": ""ACH_BRONZE"", ""achieved"": 1, ""unlocktime"": 1700007200 },
                                    { ""apiname"": ""ACH_HIDDEN_LOCKED"", ""achieved"": 0, ""unlocktime"": 0 },
                                    { ""apiname"": ""ACH_HIDDEN_UNLOCKED"", ""achieved"": 1, ""unlocktime"": 1700010800 },
                                    { ""apiname"": ""ACH_NO_PCT"", ""achieved"": 0, ""unlocktime"": 0 }
                                ]
                            }
                        }");
                    }

                    if (url.Contains("GetSchemaForGame"))
                    {
                        Assert.Contains("appid=1091500", url);
                        Assert.Contains("l=schinese", url);
                        return JsonOk(@"{
                            ""game"": {
                                ""availableGameStats"": {
                                    ""achievements"": [
                                        { ""name"": ""ACH_GOLD"", ""displayName"": ""传奇传奇"", ""description"": ""极少数人达成"", ""hidden"": 0, ""icon"": ""https://cdn.example/gold.jpg"", ""icongray"": ""https://cdn.example/gold_gray.jpg"" },
                                        { ""name"": ""ACH_SILVER"", ""displayName"": ""夜之城专家"", ""description"": ""完成高难度挑战"", ""hidden"": 0, ""icon"": ""https://cdn.example/silver.jpg"", ""icongray"": ""https://cdn.example/silver_gray.jpg"" },
                                        { ""name"": ""ACH_BRONZE"", ""displayName"": ""初次启程"", ""description"": ""完成序章"", ""hidden"": 0, ""icon"": ""https://cdn.example/bronze.jpg"", ""icongray"": ""https://cdn.example/bronze_gray.jpg"" },
                                        { ""name"": ""ACH_HIDDEN_LOCKED"", ""displayName"": ""终极剧透"", ""description"": ""隐藏结局真相"", ""hidden"": 1, ""icon"": ""https://cdn.example/h1.jpg"", ""icongray"": ""https://cdn.example/h1_gray.jpg"" },
                                        { ""name"": ""ACH_HIDDEN_UNLOCKED"", ""displayName"": ""秘密已揭晓"", ""description"": ""你已解锁此隐藏成就"", ""hidden"": 1, ""icon"": ""https://cdn.example/h2.jpg"", ""icongray"": ""https://cdn.example/h2_gray.jpg"" },
                                        { ""name"": ""ACH_NO_PCT"", ""displayName"": ""无统计成就"", ""description"": ""全服百分比缺失"", ""hidden"": 0, ""icon"": ""https://cdn.example/np.jpg"", ""icongray"": ""https://cdn.example/np_gray.jpg"" }
                                    ]
                                }
                            }
                        }");
                    }

                    if (url.Contains("GetGlobalAchievementPercentagesForApp"))
                    {
                        Assert.Contains("gameid=1091500", url);
                        return JsonOk(@"{
                            ""achievementpercentages"": {
                                ""achievements"": [
                                    { ""name"": ""ACH_GOLD"", ""percent"": 5.0 },
                                    { ""name"": ""ACH_SILVER"", ""percent"": ""20.0"" },
                                    { ""name"": ""ACH_BRONZE"", ""percent"": 20.1 },
                                    { ""name"": ""ACH_HIDDEN_LOCKED"", ""percent"": 1.2 },
                                    { ""name"": ""ACH_HIDDEN_UNLOCKED"", ""percent"": 12.5 }
                                ]
                            }
                        }");
                    }

                    return Status(HttpStatusCode.NotFound);
                });

                using var service = new SteamTrophyService("MYKEY", "76561198012345678", temp, handler, () => clock.UtcNow);
                var data = await service.GetTrophiesAsync(MakeSteamGame("1091500"), forceRefresh: false, CancellationToken.None);

                Assert.True(data.Available);
                Assert.False(data.Platinum);
                Assert.Equal("1091500", data.GameKey);
                Assert.Equal(6, data.Total);
                Assert.Equal(4, data.Unlocked);
                // 已解锁：ACH_GOLD(5.0% Gold), ACH_SILVER(20.0% Silver), ACH_HIDDEN_UNLOCKED(12.5% Silver), ACH_BRONZE(20.1% Bronze)
                // 未解锁的 ACH_HIDDEN_LOCKED(1.2% Gold) 与 ACH_NO_PCT(Bronze) 不计入已获得三色汇总
                Assert.Equal(1, data.Gold);
                Assert.Equal(2, data.Silver);
                Assert.Equal(1, data.Bronze);

                Assert.Equal(6, data.Items.Length);
                Assert.Equal("ACH_GOLD", data.Items[0].ApiName);
                Assert.Equal("传奇传奇", data.Items[0].Name);
                Assert.Equal("Gold", data.Items[0].Tier);
                Assert.Equal("https://cdn.example/gold.jpg", data.Items[0].IconUrl);
                Assert.Equal(DateTimeOffset.FromUnixTimeSeconds(1700000000).UtcDateTime, data.Items[0].UnlockTimeUtc);

                // 隐藏未解锁：保留 Hidden=true，未解锁图标使用 icongray，无伪造解锁时间
                var hiddenLocked = data.Items[3];
                Assert.Equal("ACH_HIDDEN_LOCKED", hiddenLocked.ApiName);
                Assert.True(hiddenLocked.Hidden);
                Assert.False(hiddenLocked.Unlocked);
                Assert.Null(hiddenLocked.UnlockTimeUtc);
                Assert.Equal("Gold", hiddenLocked.Tier);
                Assert.Equal("https://cdn.example/h1_gray.jpg", hiddenLocked.IconUrl);

                // 隐藏已解锁：Hidden=true 且 Unlocked=true，使用彩色 icon 与真实内容
                var hiddenUnlocked = data.Items[4];
                Assert.True(hiddenUnlocked.Hidden);
                Assert.True(hiddenUnlocked.Unlocked);
                Assert.Equal("秘密已揭晓", hiddenUnlocked.Name);
                Assert.Equal("https://cdn.example/h2.jpg", hiddenUnlocked.IconUrl);
                Assert.NotNull(hiddenUnlocked.UnlockTimeUtc);

                // 缺失全服百分比：GlobalPercent=null，默认铜
                var noPct = data.Items[5];
                Assert.Null(noPct.GlobalPercent);
                Assert.Equal("Bronze", noPct.Tier);
                Assert.Equal("https://cdn.example/np_gray.jpg", noPct.IconUrl);

                // 缓存文件已写入
                Assert.True(File.Exists(service.GetCachePath(1091500)));
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public async Task GetTrophiesAsync_AllUnlocked_SetsPlatinumTrue()
        {
            string temp = CreateTempDir("trophy-platinum");
            try
            {
                var handler = new StubHttpHandler(req =>
                {
                    string url = req.RequestUri!.AbsoluteUri;
                    if (url.Contains("GetPlayerAchievements"))
                    {
                        return JsonOk(@"{
                            ""playerstats"": {
                                ""success"": true,
                                ""achievements"": [
                                    { ""apiname"": ""A1"", ""achieved"": 1, ""unlocktime"": 1700000001 },
                                    { ""apiname"": ""A2"", ""achieved"": 1, ""unlocktime"": 1700000002 }
                                ]
                            }
                        }");
                    }
                    if (url.Contains("GetSchemaForGame"))
                    {
                        return JsonOk(@"{
                            ""game"": {
                                ""availableGameStats"": {
                                    ""achievements"": [
                                        { ""name"": ""A1"", ""displayName"": ""成就一"", ""description"": ""说明一"", ""hidden"": 0 },
                                        { ""name"": ""A2"", ""displayName"": ""成就二"", ""description"": ""说明二"", ""hidden"": 0 }
                                    ]
                                }
                            }
                        }");
                    }
                    return JsonOk(@"{
                        ""achievementpercentages"": {
                            ""achievements"": [
                                { ""name"": ""A1"", ""percent"": 2.5 },
                                { ""name"": ""A2"", ""percent"": 55.0 }
                            ]
                        }
                    }");
                });

                using var service = new SteamTrophyService("K", "76561198000000002", temp, handler);
                var data = await service.GetTrophiesAsync(MakeSteamGame("400"), false, CancellationToken.None);

                Assert.True(data.Available);
                Assert.True(data.Platinum);
                Assert.Equal(2, data.Total);
                Assert.Equal(2, data.Unlocked);
                Assert.Equal(1, data.Gold);
                Assert.Equal(0, data.Silver);
                Assert.Equal(1, data.Bronze);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Theory]
        [InlineData(0.0, "Gold")]
        [InlineData(4.99, "Gold")]
        [InlineData(5.0, "Gold")]
        [InlineData(5.01, "Silver")]
        [InlineData(20.0, "Silver")]
        [InlineData(20.01, "Bronze")]
        [InlineData(99.5, "Bronze")]
        [InlineData(null, "Bronze")]
        public void ClassifyRarityTier_FollowsExplicitThresholds(double? percent, string expectedTier)
        {
            Assert.Equal(expectedTier, SteamTrophyService.ClassifyRarityTier(percent));
        }

        // --- Graceful Degradation when Global Percentages Endpoint Fails ---

        [Fact]
        public async Task GetTrophiesAsync_GlobalPercentagesFails_GracefullyDegradesToBronzeWithoutBlocking()
        {
            string temp = CreateTempDir("trophy-global-fail");
            try
            {
                var handler = new StubHttpHandler(req =>
                {
                    string url = req.RequestUri!.AbsoluteUri;
                    if (url.Contains("GetPlayerAchievements"))
                    {
                        return JsonOk(@"{
                            ""playerstats"": {
                                ""success"": true,
                                ""achievements"": [
                                    { ""apiname"": ""A1"", ""achieved"": 1, ""unlocktime"": 1700000100 }
                                ]
                            }
                        }");
                    }
                    if (url.Contains("GetSchemaForGame"))
                    {
                        return JsonOk(@"{
                            ""game"": {
                                ""availableGameStats"": {
                                    ""achievements"": [
                                        { ""name"": ""A1"", ""displayName"": ""首胜"", ""description"": ""首次胜利"", ""hidden"": 0 }
                                    ]
                                }
                            }
                        }");
                    }
                    // 全服百分比返回 500
                    return Status(HttpStatusCode.InternalServerError, "upstream error");
                });

                using var service = new SteamTrophyService("K", "76561198000000003", temp, handler);
                var data = await service.GetTrophiesAsync(MakeSteamGame("570"), false, CancellationToken.None);

                Assert.True(data.Available);
                Assert.True(data.Platinum);
                Assert.Single(data.Items);
                Assert.Null(data.Items[0].GlobalPercent);
                Assert.Equal("Bronze", data.Items[0].Tier);
                Assert.Equal(1, data.Bronze);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        // --- Cache Hit, Expiry Refresh, Atomic .bak, Offline Fallback ---

        [Fact]
        public async Task GetTrophiesAsync_CacheHitAvoidsNetwork_ExpiryRefreshesAtomically_Http500FallsBackToCache()
        {
            string temp = CreateTempDir("trophy-cache-fallback");
            try
            {
                var clock = new FakeClock();
                int phase = 1; // 1 = initial (1/2), 2 = refreshed (2/2), 3 = HTTP 500
                var handler = new StubHttpHandler(req =>
                {
                    if (phase == 3)
                        return Status(HttpStatusCode.InternalServerError, "Steam down");

                    string url = req.RequestUri!.AbsoluteUri;
                    if (url.Contains("GetPlayerAchievements"))
                    {
                        int a2 = phase == 1 ? 0 : 1;
                        return JsonOk(@"{
                            ""playerstats"": {
                                ""success"": true,
                                ""achievements"": [
                                    { ""apiname"": ""A1"", ""achieved"": 1, ""unlocktime"": 1700000100 },
                                    { ""apiname"": ""A2"", ""achieved"": " + a2 + @", ""unlocktime"": 1700000200 }
                                ]
                            }
                        }");
                    }
                    if (url.Contains("GetSchemaForGame"))
                    {
                        return JsonOk(@"{
                            ""game"": {
                                ""availableGameStats"": {
                                    ""achievements"": [
                                        { ""name"": ""A1"", ""displayName"": ""一"", ""description"": ""D1"", ""hidden"": 0 },
                                        { ""name"": ""A2"", ""displayName"": ""二"", ""description"": ""D2"", ""hidden"": 0 }
                                    ]
                                }
                            }
                        }");
                    }
                    return JsonOk(@"{ ""achievementpercentages"": { ""achievements"": [ { ""name"": ""A1"", ""percent"": 3.0 }, { ""name"": ""A2"", ""percent"": 15.0 } ] } }");
                });

                using var service = new SteamTrophyService("K", "76561198000000004", temp, handler, () => clock.UtcNow);
                var game = MakeSteamGame("620");

                // 1. 首次拉取落盘
                var first = await service.GetTrophiesAsync(game, false, CancellationToken.None);
                Assert.Equal(1, first.Unlocked);
                Assert.False(first.Platinum);
                int callsAfterFirst = handler.RequestedUris.Count;
                Assert.Equal(3, callsAfterFirst);
                Assert.True(File.Exists(service.GetCachePath(620)));

                // 2. 10 分钟后（仍在 15 分钟 TTL 内）命中缓存，不发任何网络请求
                clock.Advance(TimeSpan.FromMinutes(10));
                var cached = await service.GetTrophiesAsync(game, false, CancellationToken.None);
                Assert.Equal(1, cached.Unlocked);
                Assert.Equal(callsAfterFirst, handler.RequestedUris.Count);

                // 3. 再过 6 分钟（已超过 15 分钟 TTL）自动刷新并原子替换生成 .bak
                phase = 2;
                clock.Advance(TimeSpan.FromMinutes(6));
                var refreshed = await service.GetTrophiesAsync(game, false, CancellationToken.None);
                Assert.Equal(2, refreshed.Unlocked);
                Assert.True(refreshed.Platinum);
                Assert.Equal(6, handler.RequestedUris.Count);
                Assert.True(File.Exists(service.GetCachePath(620) + ".bak"));

                // 4. 再过 20 分钟后 Steam 返回 HTTP 500，安全回退到上次成功缓存
                phase = 3;
                clock.Advance(TimeSpan.FromMinutes(20));
                var fallback = await service.GetTrophiesAsync(game, false, CancellationToken.None);
                Assert.True(fallback.Available);
                Assert.Equal(2, fallback.Unlocked);
                Assert.True(fallback.Platinum);
                Assert.NotNull(service.LastDiagnostic);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        // --- Corrupt Cache Safety ---

        [Fact]
        public async Task GetTrophiesAsync_CorruptCacheFile_IgnoredSafelyWithoutCrashing()
        {
            string temp = CreateTempDir("trophy-corrupt-cache");
            try
            {
                // 无凭据且缓存损坏 -> 返回 Available=false，不抛异常
                using (var offlineService = new SteamTrophyService("", "", temp))
                {
                    string cachePath = offlineService.GetCachePath(888);
                    Directory.CreateDirectory(Path.GetDirectoryName(cachePath)!);
                    File.WriteAllText(cachePath, "{not valid json!!!", Encoding.UTF8);

                    var result = await offlineService.GetTrophiesAsync(MakeSteamGame("888"), false, CancellationToken.None);
                    Assert.False(result.Available);
                    Assert.Empty(result.Items);
                }

                // 有凭据时，忽略坏缓存并正常联网覆盖恢复
                var handler = new StubHttpHandler(req =>
                {
                    string url = req.RequestUri!.AbsoluteUri;
                    if (url.Contains("GetPlayerAchievements"))
                        return JsonOk(@"{ ""playerstats"": { ""success"": true, ""achievements"": [ { ""apiname"": ""OK1"", ""achieved"": 1, ""unlocktime"": 1700000999 } ] } }");
                    if (url.Contains("GetSchemaForGame"))
                        return JsonOk(@"{ ""game"": { ""availableGameStats"": { ""achievements"": [ { ""name"": ""OK1"", ""displayName"": ""恢复成功"", ""description"": ""描述"", ""hidden"": 0 } ] } } }");
                    return JsonOk(@"{ ""achievementpercentages"": { ""achievements"": [] } }");
                });

                using (var onlineService = new SteamTrophyService("K", "76561198000000005", temp, handler))
                {
                    var recovered = await onlineService.GetTrophiesAsync(MakeSteamGame("888"), false, CancellationToken.None);
                    Assert.True(recovered.Available);
                    Assert.Single(recovered.Items);
                    Assert.Equal("恢复成功", recovered.Items[0].Name);
                }
            }
            finally
            {
                TryDelete(temp);
            }
        }

        // --- ForceRefresh Throttling & Cancellation ---

        [Fact]
        public async Task GetTrophiesAsync_ForceRefreshThrottlesWithin30SecondsAndRespectsCancellation()
        {
            string temp = CreateTempDir("trophy-throttle-cancel");
            try
            {
                var clock = new FakeClock();
                int unlockedCount = 1;
                var handler = new StubHttpHandler(async (req, ct) =>
                {
                    await Task.Delay(5, ct);
                    string url = req.RequestUri!.AbsoluteUri;
                    if (url.Contains("GetPlayerAchievements"))
                    {
                        int a2 = unlockedCount >= 2 ? 1 : 0;
                        return JsonOk(@"{
                            ""playerstats"": {
                                ""success"": true,
                                ""achievements"": [
                                    { ""apiname"": ""A1"", ""achieved"": 1, ""unlocktime"": 1700000100 },
                                    { ""apiname"": ""A2"", ""achieved"": " + a2 + @", ""unlocktime"": 1700000200 }
                                ]
                            }
                        }");
                    }
                    if (url.Contains("GetSchemaForGame"))
                    {
                        return JsonOk(@"{
                            ""game"": {
                                ""availableGameStats"": {
                                    ""achievements"": [
                                        { ""name"": ""A1"", ""displayName"": ""A1"", ""description"": ""D1"", ""hidden"": 0 },
                                        { ""name"": ""A2"", ""displayName"": ""A2"", ""description"": ""D2"", ""hidden"": 0 }
                                    ]
                                }
                            }
                        }");
                    }
                    return JsonOk(@"{ ""achievementpercentages"": { ""achievements"": [] } }");
                });

                using var service = new SteamTrophyService("K", "76561198000000006", temp, handler, () => clock.UtcNow);
                var game = MakeSteamGame("999");

                // 首次拉取
                var r1 = await service.GetTrophiesAsync(game, false, CancellationToken.None);
                Assert.Equal(1, r1.Unlocked);
                Assert.Equal(3, handler.RequestedUris.Count);

                // 10 秒后强制刷新被 30 秒节流拦截，不发请求
                unlockedCount = 2;
                clock.Advance(TimeSpan.FromSeconds(10));
                var throttled = await service.GetTrophiesAsync(game, forceRefresh: true, CancellationToken.None);
                Assert.Equal(1, throttled.Unlocked);
                Assert.Equal(3, handler.RequestedUris.Count);

                // 31 秒后超过节流窗口，强制刷新放行
                clock.Advance(TimeSpan.FromSeconds(21));
                var refreshed = await service.GetTrophiesAsync(game, forceRefresh: true, CancellationToken.None);
                Assert.Equal(2, refreshed.Unlocked);
                Assert.Equal(6, handler.RequestedUris.Count);

                // 预取消令牌立即抛出 OperationCanceledException
                using var preCancelled = new CancellationTokenSource();
                preCancelled.Cancel();
                await Assert.ThrowsAnyAsync<OperationCanceledException>(() =>
                    service.GetTrophiesAsync(game, forceRefresh: false, preCancelled.Token));

                // 请求进行中取消，抛出 OperationCanceledException 而非静默吞掉
                var slowHandler = new StubHttpHandler(async (req, ct) =>
                {
                    await Task.Delay(TimeSpan.FromSeconds(10), ct);
                    return JsonOk("{}");
                });
                using var slowService = new SteamTrophyService("K", "76561198000000006", temp, slowHandler, () => clock.UtcNow);
                using var midFlightCts = new CancellationTokenSource(TimeSpan.FromMilliseconds(30));
                await Assert.ThrowsAnyAsync<OperationCanceledException>(() =>
                    slowService.GetTrophiesAsync(MakeSteamGame("12345"), forceRefresh: true, midFlightCts.Token));
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public async Task GetTrophiesAsync_RedactsApiKeyFromDiagnosticOnHttpAndNetworkFailure()
        {
            string temp = CreateTempDir("trophy-redact");
            const string secretKey = "SECRET_TROPHY_KEY_888";
            try
            {
                var leakingHandler = new StubHttpHandler(req =>
                    throw new HttpRequestException("Request failed: " + req.RequestUri!.AbsoluteUri));
                using (var service = new SteamTrophyService(secretKey, "76561198000000007", temp, leakingHandler))
                {
                    var result = await service.GetTrophiesAsync(MakeSteamGame("1245620"), forceRefresh: true, CancellationToken.None);
                    Assert.False(result.Available);
                    Assert.False(string.IsNullOrWhiteSpace(service.LastDiagnostic));
                    Assert.DoesNotContain(secretKey, service.LastDiagnostic!, StringComparison.Ordinal);
                    Assert.Contains("key=***", service.LastDiagnostic!, StringComparison.Ordinal);
                }

                var forbiddenHandler = new StubHttpHandler(_ => Status(HttpStatusCode.Forbidden, "forbidden"));
                using (var service = new SteamTrophyService(secretKey, "76561198000000007", temp, forbiddenHandler))
                {
                    var result = await service.GetTrophiesAsync(MakeSteamGame("1245620"), forceRefresh: true, CancellationToken.None);
                    Assert.False(result.Available);
                    Assert.False(string.IsNullOrWhiteSpace(service.LastDiagnostic));
                    Assert.Contains("403", service.LastDiagnostic!, StringComparison.Ordinal);
                    Assert.DoesNotContain(secretKey, service.LastDiagnostic!, StringComparison.Ordinal);
                }
            }
            finally
            {
                TryDelete(temp);
            }
        }
    }
}
