using System;
using System.IO;
using System.Linq;
using ModularShell.Standalone;
using Xunit;

namespace Shell.Standalone.Tests
{
    public sealed class StandaloneAppConfigTests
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

        // --- StartupOptions ---

        [Fact]
        public void StartupOptions_DefaultValues_UseDefaultDataRootAndFullscreen()
        {
            var empty = StartupOptions.Parse(Array.Empty<string>());
            Assert.Equal(StartupOptions.DefaultDataRoot(), empty.DataRoot);
            Assert.EndsWith("ModularShell", empty.DataRoot, StringComparison.Ordinal);
            Assert.False(empty.Windowed);
            Assert.False(empty.SafeMode);

            var nullArgs = StartupOptions.Parse(null);
            Assert.Equal(StartupOptions.DefaultDataRoot(), nullArgs.DataRoot);
            Assert.False(nullArgs.Windowed);
            Assert.False(nullArgs.SafeMode);
        }

        [Fact]
        public void StartupOptions_DefaultDataRoot_PrefersLocalAppDataEnvThenSpecialFolder()
        {
            string fromEnv = StartupOptions.DefaultDataRoot(
                key => key == "LOCALAPPDATA" ? "/custom/localappdata" : null,
                _ => "/fallback/folder");
            Assert.Equal(Path.Combine("/custom/localappdata", "ModularShell"), fromEnv);

            string fromSpecialFolder = StartupOptions.DefaultDataRoot(
                _ => null,
                folder => folder == Environment.SpecialFolder.LocalApplicationData ? "/special/local" : null);
            Assert.Equal(Path.Combine("/special/local", "ModularShell"), fromSpecialFolder);
        }

        [Fact]
        public void StartupOptions_ParsesDataWindowedAndSafeFlags()
        {
            string temp = CreateTempDir("startup-opts");
            try
            {
                string customPath = Path.Combine(temp, "user-data");
                var opts = StartupOptions.Parse(new[] { "--data", customPath, "--windowed", "--safe" });
                Assert.Equal(Path.GetFullPath(customPath), opts.DataRoot);
                Assert.True(opts.Windowed);
                Assert.True(opts.SafeMode);

                string inlinePath = Path.Combine(temp, "inline-data");
                var inlineOpts = StartupOptions.Parse(new[] { "--DATA=" + inlinePath, "--WINDOWED", "--SAFE" });
                Assert.Equal(Path.GetFullPath(inlinePath), inlineOpts.DataRoot);
                Assert.True(inlineOpts.Windowed);
                Assert.True(inlineOpts.SafeMode);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public void StartupOptions_MissingDataValue_KeepsDefaultAndPreservesFollowingFlags()
        {
            var trailing = StartupOptions.Parse(new[] { "--data" }, "/default/ModularShell");
            Assert.Equal("/default/ModularShell", trailing.DataRoot);

            var followedByFlag = StartupOptions.Parse(new[] { "--data", "--safe", "--windowed" }, "/default/ModularShell");
            Assert.Equal("/default/ModularShell", followedByFlag.DataRoot);
            Assert.True(followedByFlag.SafeMode);
            Assert.True(followedByFlag.Windowed);
        }

        // --- StandaloneSettings ---

        [Fact]
        public void StandaloneSettings_MissingFile_ReturnsDefaultsWithoutDiagnostic()
        {
            string temp = CreateTempDir("settings-missing");
            try
            {
                var loaded = StandaloneSettings.Load(temp);
                Assert.Equal(StandaloneSettings.CurrentSchema, loaded.Schema);
                Assert.Equal(string.Empty, loaded.SteamApiKey);
                Assert.Equal(string.Empty, loaded.SteamId64);
                Assert.True(loaded.ScanSteam);
                Assert.True(loaded.ScanEpic);
                Assert.True(loaded.ScanXbox);
                Assert.True(loaded.StartFullscreen);
                Assert.True(loaded.EnableSdlGamepad);
                Assert.False(loaded.AutoSyncOwnedSteam);
                Assert.Null(loaded.Diagnostic);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public void StandaloneSettings_AtomicSaveCreatesBackupAndRoundTripsAllFields()
        {
            string temp = CreateTempDir("settings-save");
            try
            {
                string settingsPath = StandaloneSettings.GetPath(temp);
                string backupPath = settingsPath + ".bak";

                var first = new StandaloneSettings
                {
                    SteamApiKey = "TEST_KEY_1",
                    SteamId64 = "76561198000000001",
                    ScanSteam = true,
                    ScanEpic = false,
                    ScanXbox = false,
                    StartFullscreen = false,
                    EnableSdlGamepad = false,
                    AutoSyncOwnedSteam = true
                };
                first.Save(temp);

                Assert.True(File.Exists(settingsPath));
                Assert.False(File.Exists(backupPath));
                Assert.Empty(Directory.GetFiles(Path.GetDirectoryName(settingsPath), "*.tmp"));

                var reloadedFirst = StandaloneSettings.Load(temp);
                Assert.Null(reloadedFirst.Diagnostic);
                Assert.Equal(1, reloadedFirst.Schema);
                Assert.Equal("TEST_KEY_1", reloadedFirst.SteamApiKey);
                Assert.Equal("76561198000000001", reloadedFirst.SteamId64);
                Assert.True(reloadedFirst.ScanSteam);
                Assert.False(reloadedFirst.ScanEpic);
                Assert.False(reloadedFirst.ScanXbox);
                Assert.False(reloadedFirst.StartFullscreen);
                Assert.False(reloadedFirst.EnableSdlGamepad);
                Assert.True(reloadedFirst.AutoSyncOwnedSteam);

                // 二次保存：生成 .bak 备份保留上一份内容，且不残留 .tmp 文件
                string firstJson = File.ReadAllText(settingsPath);
                reloadedFirst.SteamApiKey = "TEST_KEY_2";
                reloadedFirst.ScanEpic = true;
                reloadedFirst.Save(temp);

                Assert.True(File.Exists(backupPath));
                Assert.Equal(firstJson, File.ReadAllText(backupPath));
                Assert.Empty(Directory.GetFiles(Path.GetDirectoryName(settingsPath), "*.tmp"));

                var reloadedSecond = StandaloneSettings.Load(temp);
                Assert.Null(reloadedSecond.Diagnostic);
                Assert.Equal("TEST_KEY_2", reloadedSecond.SteamApiKey);
                Assert.True(reloadedSecond.ScanEpic);
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public void StandaloneSettings_PartialJson_PreservesDefaultsForOmittedFields()
        {
            string temp = CreateTempDir("settings-partial");
            try
            {
                string path = StandaloneSettings.GetPath(temp);
                Directory.CreateDirectory(Path.GetDirectoryName(path));
                File.WriteAllText(path, "{\"schema\":1,\"steamId64\":\"76561198012345678\",\"autoSyncOwnedSteam\":true}");

                var loaded = StandaloneSettings.Load(temp);
                Assert.Null(loaded.Diagnostic);
                Assert.Equal(1, loaded.Schema);
                Assert.Equal("76561198012345678", loaded.SteamId64);
                Assert.Equal(string.Empty, loaded.SteamApiKey);
                Assert.True(loaded.ScanSteam);
                Assert.True(loaded.ScanEpic);
                Assert.True(loaded.ScanXbox);
                Assert.True(loaded.StartFullscreen);
                Assert.True(loaded.EnableSdlGamepad);
                Assert.True(loaded.AutoSyncOwnedSteam);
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
        [InlineData("{\"schema\":2,\"scanSteam\":false}")]
        [InlineData("{\"schema\":\"1\"}")]
        public void StandaloneSettings_CorruptOrUnsupportedSchema_FallsBackToDefaultsWithDiagnostic(string invalidContent)
        {
            string temp = CreateTempDir("settings-corrupt");
            try
            {
                string path = StandaloneSettings.GetPath(temp);
                Directory.CreateDirectory(Path.GetDirectoryName(path));
                File.WriteAllText(path, invalidContent);

                var loaded = StandaloneSettings.Load(temp);
                Assert.False(string.IsNullOrWhiteSpace(loaded.Diagnostic));
                Assert.Equal(StandaloneSettings.CurrentSchema, loaded.Schema);
                Assert.Equal(string.Empty, loaded.SteamApiKey);
                Assert.Equal(string.Empty, loaded.SteamId64);
                Assert.True(loaded.ScanSteam);
                Assert.True(loaded.ScanEpic);
                Assert.True(loaded.ScanXbox);
                Assert.True(loaded.StartFullscreen);
                Assert.True(loaded.EnableSdlGamepad);
                Assert.False(loaded.AutoSyncOwnedSteam);

                // 回退不覆盖用户原文件
                Assert.Equal(invalidContent, File.ReadAllText(path));
            }
            finally
            {
                TryDelete(temp);
            }
        }

        [Fact]
        public void StandaloneSettings_SaveInvalidSchema_ThrowsWithoutTouchingDisk()
        {
            string temp = CreateTempDir("settings-bad-save");
            try
            {
                var invalid = new StandaloneSettings { Schema = 99 };
                Assert.Throws<InvalidDataException>(() => invalid.Save(temp));
                Assert.False(File.Exists(StandaloneSettings.GetPath(temp)));
            }
            finally
            {
                TryDelete(temp);
            }
        }
    }
}
