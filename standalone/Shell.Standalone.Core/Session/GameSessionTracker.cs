using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Threading;

namespace ModularShell.Standalone
{
    /// <summary>会话追踪器可调参数（启动宽限期、轮询间隔、退出防抖阈值）。</summary>
    public sealed class GameSessionTrackerOptions
    {
        public TimeSpan PollInterval { get; set; } = TimeSpan.FromSeconds(1);
        public TimeSpan StartupGracePeriod { get; set; } = TimeSpan.FromSeconds(30);
        public int SteamExitSampleThreshold { get; set; } = 2;
        public int ProcessExitSampleThreshold { get; set; } = 3;
        public TimeSpan ProcessExitGracePeriod { get; set; } = TimeSpan.FromSeconds(3);
        public bool EnableBackgroundPolling { get; set; } = true;
    }

    /// <summary>
    /// 独立版游戏会话生命周期追踪器：
    /// Steam 优先轮询注册表 RunningAppID 与 Apps/&lt;appid&gt;/Running；
    /// Epic / Xbox / 本地游戏按安装目录及新进程名集合监测并防套娃启动器退出抖动。
    /// 支持注入确定性时钟与 PollOnce() 步进驱动测试。
    /// </summary>
    public sealed class GameSessionTracker : IDisposable
    {
        public const string SteamAppsRegistryPrefix = @"Software\Valve\Steam\Apps\";
        public const string RunningAppIdValueName = "RunningAppID";
        public const string AppRunningValueName = "Running";

        private static readonly TimeSpan TimerJitterTolerance = TimeSpan.FromMilliseconds(50);

        private enum SessionPhase
        {
            Starting,
            Running
        }

        private sealed class ActiveSession
        {
            public GameItem Item { get; init; } = null!;
            public bool IsSteam { get; init; }
            public string? SteamAppId { get; init; }
            public int? SteamAppIdInt { get; init; }
            public string? NormalizedInstallDirectory { get; init; }
            public string? ExpectedExecutableName { get; init; }
            public string? ExpectedExecutableBaseName { get; init; }
            public HashSet<int> BaselineProcessIds { get; init; } = new HashSet<int>();
            public SessionPhase Phase { get; set; }
            public DateTime LaunchStartedUtc { get; init; }
            public DateTime RunningStartedUtc { get; set; }
            public DateTime LastRunningUtc { get; set; }
            public int ConsecutiveMisses { get; set; }
        }

        private readonly object gate = new object();
        private readonly IWindowsRegistry? registry;
        private readonly IProcessInspector? processInspector;
        private readonly Func<DateTime> clock;
        private readonly GameSessionTrackerOptions options;
        private Timer? pollTimer;
        private ActiveSession? active;
        private GameSessionState? currentState;
        private bool polling;
        private bool disposed;

        public GameSessionTracker(
            IWindowsRegistry? registry = null,
            IProcessInspector? processInspector = null,
            Func<DateTime>? clock = null,
            GameSessionTrackerOptions? options = null)
        {
            this.registry = registry;
            this.processInspector = processInspector;
            this.clock = clock ?? (() => DateTime.UtcNow);
            this.options = options != null ? CloneOptions(options) : new GameSessionTrackerOptions();
        }

        /// <summary>会话状态变更事件（启动中 / 运行中 / 已退出 / 已结束）。</summary>
        public event Action<GameSessionState>? SessionChanged;

        /// <summary>运行过的会话正常退出时触发，参数依次为游戏条目、本次游玩秒数、结束 UTC 时间。</summary>
        public event Action<GameItem, ulong, DateTime>? SessionCompleted;

        /// <summary>当前是否处于追踪中的会话。</summary>
        public bool IsTracking
        {
            get
            {
                lock (gate)
                {
                    return active != null;
                }
            }
        }

        /// <summary>最近一次广播的会话状态快照。</summary>
        public GameSessionState? CurrentState
        {
            get
            {
                lock (gate)
                {
                    return currentState;
                }
            }
        }

        /// <summary>开始追踪一次游戏启动，并立即广播“启动中”状态。</summary>
        public void StartTracking(GameItem item, string? expectedExecutableName = null)
        {
            if (item == null)
                throw new ArgumentNullException(nameof(item));

            bool isSteam = string.Equals(item.Provider, "steam", StringComparison.OrdinalIgnoreCase);
            HashSet<int> baseline = isSteam ? new HashSet<int>() : CaptureBaselineProcesses();

            string? steamAppId = isSteam ? item.ItemId?.Trim() : null;
            int? steamAppIdInt = null;
            if (!string.IsNullOrWhiteSpace(steamAppId)
                && int.TryParse(steamAppId, NumberStyles.Integer, CultureInfo.InvariantCulture, out int parsedAppId)
                && parsedAppId > 0)
            {
                steamAppIdInt = parsedAppId;
            }

            string? normalizedInstallDir = NormalizeDirectoryPath(item.InstallDirectory);
            if (IsSharedSystemDirectory(normalizedInstallDir))
            {
                normalizedInstallDir = null;
            }
            string? normalizedExeName = ExtractExecutableFileName(expectedExecutableName);
            string? normalizedExeBase = StripExeExtension(normalizedExeName);

            DateTime nowUtc = NowUtc();
            GameSessionState? priorCompletedState = null;
            (GameItem Item, ulong Seconds, DateTime EndedUtc)? priorCompletion = null;
            GameSessionState startingState;

            lock (gate)
            {
                if (disposed)
                    throw new ObjectDisposedException(nameof(GameSessionTracker));

                if (active != null)
                {
                    if (active.Phase == SessionPhase.Running)
                    {
                        ulong seconds = ComputePlayedSeconds(active.RunningStartedUtc, nowUtc);
                        priorCompletion = (active.Item, seconds, nowUtc);
                        priorCompletedState = new GameSessionState
                        {
                            Item = active.Item,
                            State = "已退出",
                            Busy = false,
                            Message = "已退出 " + FormatTitle(active.Item)
                        };
                    }
                    active = null;
                }

                active = new ActiveSession
                {
                    Item = item,
                    IsSteam = isSteam,
                    SteamAppId = steamAppId,
                    SteamAppIdInt = steamAppIdInt,
                    NormalizedInstallDirectory = normalizedInstallDir,
                    ExpectedExecutableName = normalizedExeName,
                    ExpectedExecutableBaseName = normalizedExeBase,
                    BaselineProcessIds = baseline,
                    Phase = SessionPhase.Starting,
                    LaunchStartedUtc = nowUtc,
                    RunningStartedUtc = nowUtc,
                    LastRunningUtc = nowUtc,
                    ConsecutiveMisses = 0
                };

                startingState = new GameSessionState
                {
                    Item = item,
                    State = "启动中",
                    Busy = true,
                    Message = "正在启动 " + FormatTitle(item)
                };
                currentState = startingState;

                EnsureTimerStartedLocked();
            }

            if (priorCompletion.HasValue)
            {
                InvokeSessionCompleted(priorCompletion.Value.Item, priorCompletion.Value.Seconds, priorCompletion.Value.EndedUtc);
                if (priorCompletedState != null)
                    InvokeSessionChanged(priorCompletedState);
            }

            InvokeSessionChanged(startingState);
        }

        /// <summary>执行单次确定性采样，供后台定时轮询及单元测试直接驱动。</summary>
        public void PollOnce()
        {
            ActiveSession? snapshot;
            lock (gate)
            {
                if (disposed || active == null || polling)
                    return;
                polling = true;
                snapshot = active;
            }

            bool isRunning = false;
            try
            {
                isRunning = ProbeIsRunning(snapshot);
            }
            catch
            {
                isRunning = false;
            }

            DateTime nowUtc = NowUtc();
            GameSessionState? stateToEmit = null;
            (GameItem Item, ulong Seconds, DateTime EndedUtc)? completionToEmit = null;

            lock (gate)
            {
                polling = false;
                if (disposed || !ReferenceEquals(active, snapshot))
                    return;

                if (snapshot.Phase == SessionPhase.Starting)
                {
                    if (isRunning)
                    {
                        snapshot.Phase = SessionPhase.Running;
                        snapshot.RunningStartedUtc = nowUtc;
                        snapshot.LastRunningUtc = nowUtc;
                        snapshot.ConsecutiveMisses = 0;

                        stateToEmit = new GameSessionState
                        {
                            Item = snapshot.Item,
                            State = "运行中",
                            Busy = true,
                            Message = "正在游玩：" + FormatTitle(snapshot.Item)
                        };
                        currentState = stateToEmit;
                    }
                    else if (nowUtc - snapshot.LaunchStartedUtc >= options.StartupGracePeriod)
                    {
                        active = null;
                        StopTimerLocked();

                        stateToEmit = new GameSessionState
                        {
                            Item = snapshot.Item,
                            State = "已结束",
                            Busy = false,
                            Message = "启动已取消或未检测到游戏运行"
                        };
                        currentState = stateToEmit;
                    }
                }
                else
                {
                    if (isRunning)
                    {
                        snapshot.LastRunningUtc = nowUtc;
                        snapshot.ConsecutiveMisses = 0;
                    }
                    else
                    {
                        snapshot.ConsecutiveMisses++;
                        if (HasReachedExitThreshold(snapshot, nowUtc))
                        {
                            ulong playedSeconds = ComputePlayedSeconds(snapshot.RunningStartedUtc, nowUtc);
                            active = null;
                            StopTimerLocked();

                            completionToEmit = (snapshot.Item, playedSeconds, nowUtc);
                            stateToEmit = new GameSessionState
                            {
                                Item = snapshot.Item,
                                State = "已退出",
                                Busy = false,
                                Message = "已退出 " + FormatTitle(snapshot.Item)
                            };
                            currentState = stateToEmit;
                        }
                    }
                }
            }

            if (completionToEmit.HasValue)
            {
                InvokeSessionCompleted(
                    completionToEmit.Value.Item,
                    completionToEmit.Value.Seconds,
                    completionToEmit.Value.EndedUtc);
            }

            if (stateToEmit != null)
                InvokeSessionChanged(stateToEmit);
        }

        /// <summary>主动取消当前追踪（不结算游玩时长）。</summary>
        public void StopTracking()
        {
            lock (gate)
            {
                active = null;
                StopTimerLocked();
            }
        }

        public void Dispose()
        {
            Timer? timerToDispose;
            lock (gate)
            {
                if (disposed)
                    return;
                disposed = true;
                active = null;
                timerToDispose = pollTimer;
                pollTimer = null;
            }

            timerToDispose?.Dispose();
        }

        private bool HasReachedExitThreshold(ActiveSession session, DateTime nowUtc)
        {
            if (session.IsSteam)
                return session.ConsecutiveMisses >= options.SteamExitSampleThreshold;

            if (session.ConsecutiveMisses < options.ProcessExitSampleThreshold)
                return false;

            if (options.ProcessExitGracePeriod <= TimeSpan.Zero)
                return true;

            TimeSpan elapsedSinceLastSeen = nowUtc - session.LastRunningUtc;
            TimeSpan minimumDuration = options.ProcessExitGracePeriod > TimerJitterTolerance
                ? options.ProcessExitGracePeriod - TimerJitterTolerance
                : TimeSpan.Zero;
            return elapsedSinceLastSeen >= minimumDuration;
        }

        private bool ProbeIsRunning(ActiveSession session)
        {
            return session.IsSteam
                ? ProbeSteamRunning(session)
                : ProbeProcessRunning(session);
        }

        private bool ProbeSteamRunning(ActiveSession session)
        {
            if (registry == null || string.IsNullOrWhiteSpace(session.SteamAppId))
                return false;

            int? runningAppId = registry.GetCurrentUserInt(SteamScanner.SteamRegistrySubKey, RunningAppIdValueName);
            if (!runningAppId.HasValue)
            {
                string? rawRunningAppId = registry.GetCurrentUserString(SteamScanner.SteamRegistrySubKey, RunningAppIdValueName);
                if (!string.IsNullOrWhiteSpace(rawRunningAppId)
                    && int.TryParse(rawRunningAppId.Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out int parsed))
                {
                    runningAppId = parsed;
                }
            }

            if (runningAppId.HasValue && session.SteamAppIdInt.HasValue && runningAppId.Value == session.SteamAppIdInt.Value)
                return true;

            string appSubKey = SteamAppsRegistryPrefix + session.SteamAppId;
            int? appRunning = registry.GetCurrentUserInt(appSubKey, AppRunningValueName);
            if (!appRunning.HasValue)
            {
                string? rawAppRunning = registry.GetCurrentUserString(appSubKey, AppRunningValueName);
                if (!string.IsNullOrWhiteSpace(rawAppRunning)
                    && int.TryParse(rawAppRunning.Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out int parsedFlag))
                {
                    appRunning = parsedFlag;
                }
            }

            return appRunning.HasValue && appRunning.Value == 1;
        }

        private bool ProbeProcessRunning(ActiveSession session)
        {
            if (processInspector == null)
                return false;

            var processes = processInspector.ListProcesses();
            if (processes == null || processes.Count == 0)
                return false;

            foreach (var proc in processes)
            {
                if (proc == null)
                    continue;

                if (!string.IsNullOrWhiteSpace(session.NormalizedInstallDirectory)
                    && !string.IsNullOrWhiteSpace(proc.ExecutablePath)
                    && IsPathInsideDirectory(proc.ExecutablePath, session.NormalizedInstallDirectory))
                {
                    return true;
                }

                if (!string.IsNullOrWhiteSpace(session.ExpectedExecutableName)
                    && !session.BaselineProcessIds.Contains(proc.Id)
                    && MatchesExpectedExecutable(proc, session.ExpectedExecutableName, session.ExpectedExecutableBaseName))
                {
                    return true;
                }
            }

            return false;
        }

        private HashSet<int> CaptureBaselineProcesses()
        {
            var ids = new HashSet<int>();
            if (processInspector == null)
                return ids;

            try
            {
                var processes = processInspector.ListProcesses();
                if (processes != null)
                {
                    foreach (var proc in processes)
                    {
                        if (proc != null)
                            ids.Add(proc.Id);
                    }
                }
            }
            catch
            {
            }

            return ids;
        }

        private void EnsureTimerStartedLocked()
        {
            if (!options.EnableBackgroundPolling || disposed)
                return;

            TimeSpan interval = options.PollInterval > TimeSpan.Zero ? options.PollInterval : TimeSpan.FromSeconds(1);
            if (pollTimer == null)
                pollTimer = new Timer(_ => PollOnce(), null, interval, interval);
            else
                pollTimer.Change(interval, interval);
        }

        private void StopTimerLocked()
        {
            pollTimer?.Change(Timeout.InfiniteTimeSpan, Timeout.InfiniteTimeSpan);
        }

        private void InvokeSessionChanged(GameSessionState state)
        {
            var handler = SessionChanged;
            if (handler != null)
                handler(state);
        }

        private void InvokeSessionCompleted(GameItem item, ulong seconds, DateTime endedUtc)
        {
            var handler = SessionCompleted;
            if (handler != null)
                handler(item, seconds, endedUtc);
        }

        private DateTime NowUtc()
        {
            DateTime value = clock();
            if (value.Kind == DateTimeKind.Unspecified)
                return DateTime.SpecifyKind(value, DateTimeKind.Utc);
            return value.ToUniversalTime();
        }

        private static ulong ComputePlayedSeconds(DateTime startedUtc, DateTime endedUtc)
        {
            double seconds = (endedUtc - startedUtc).TotalSeconds;
            if (seconds <= 0)
                return 0UL;
            return (ulong)Math.Floor(seconds);
        }

        private static string FormatTitle(GameItem item)
        {
            return string.IsNullOrWhiteSpace(item.Title) ? (item.ItemId ?? "游戏") : item.Title;
        }

        private static bool MatchesExpectedExecutable(ProcessEntry process, string expectedFileName, string? expectedBaseName)
        {
            if (!string.IsNullOrWhiteSpace(process.Name))
            {
                string procName = process.Name.Trim();
                if (string.Equals(procName, expectedFileName, StringComparison.OrdinalIgnoreCase))
                    return true;
                if (!string.IsNullOrWhiteSpace(expectedBaseName)
                    && string.Equals(StripExeExtension(procName), expectedBaseName, StringComparison.OrdinalIgnoreCase))
                {
                    return true;
                }
            }

            if (!string.IsNullOrWhiteSpace(process.ExecutablePath))
            {
                string? exeFile = ExtractExecutableFileName(process.ExecutablePath);
                if (!string.IsNullOrWhiteSpace(exeFile))
                {
                    if (string.Equals(exeFile, expectedFileName, StringComparison.OrdinalIgnoreCase))
                        return true;
                    if (!string.IsNullOrWhiteSpace(expectedBaseName)
                        && string.Equals(StripExeExtension(exeFile), expectedBaseName, StringComparison.OrdinalIgnoreCase))
                    {
                        return true;
                    }
                }
            }

            return false;
        }

        private static bool IsPathInsideDirectory(string executablePath, string normalizedDirectory)
        {
            string? normalizedExe = NormalizeFilePath(executablePath);
            if (string.IsNullOrWhiteSpace(normalizedExe))
                return false;

            if (!normalizedExe.StartsWith(normalizedDirectory, StringComparison.OrdinalIgnoreCase))
                return false;

            if (normalizedExe.Length == normalizedDirectory.Length)
                return true;

            char boundary = normalizedExe[normalizedDirectory.Length];
            return boundary == '/' || boundary == '\\';
        }

        private static string? NormalizeDirectoryPath(string? path)
        {
            if (string.IsNullOrWhiteSpace(path))
                return null;
            string unified = path.Trim().Replace('\\', '/');
            while (unified.Contains("//", StringComparison.Ordinal))
                unified = unified.Replace("//", "/", StringComparison.Ordinal);
            unified = unified.TrimEnd('/');
            return string.IsNullOrWhiteSpace(unified) ? null : unified;
        }

        /// <summary>
        /// 识别磁盘根目录与 Windows 共享系统目录（如 Windows、System32、SysWOW64、Program Files），
        /// 避免将目录内无关系统进程误判为手动本地游戏仍在运行。
        /// </summary>
        internal static bool IsSharedSystemDirectory(string? normalizedDirectory)
        {
            if (string.IsNullOrWhiteSpace(normalizedDirectory))
                return true;

            // 磁盘根目录（如 "C:"）
            if (normalizedDirectory.Length == 2 && char.IsLetter(normalizedDirectory[0]) && normalizedDirectory[1] == ':')
                return true;

            // 跨平台可测的标准 Windows 系统/共享根目录模式（例如 C:/Windows, C:/Windows/System32, C:/Program Files）
            if (normalizedDirectory.Length >= 3 && char.IsLetter(normalizedDirectory[0]) && normalizedDirectory[1] == ':' && normalizedDirectory[2] == '/')
            {
                string tail = normalizedDirectory.Substring(3);
                if (string.Equals(tail, "Windows", StringComparison.OrdinalIgnoreCase)
                    || string.Equals(tail, "Windows/System32", StringComparison.OrdinalIgnoreCase)
                    || string.Equals(tail, "Windows/SysWOW64", StringComparison.OrdinalIgnoreCase)
                    || string.Equals(tail, "Program Files", StringComparison.OrdinalIgnoreCase)
                    || string.Equals(tail, "Program Files (x86)", StringComparison.OrdinalIgnoreCase))
                {
                    return true;
                }
            }

            foreach (var special in new[]
            {
                Environment.SpecialFolder.Windows,
                Environment.SpecialFolder.System,
                Environment.SpecialFolder.SystemX86,
                Environment.SpecialFolder.ProgramFiles,
                Environment.SpecialFolder.ProgramFilesX86
            })
            {
                string? folder = NormalizeDirectoryPath(Environment.GetFolderPath(special));
                if (!string.IsNullOrWhiteSpace(folder)
                    && string.Equals(normalizedDirectory, folder, StringComparison.OrdinalIgnoreCase))
                {
                    return true;
                }
            }

            return false;
        }

        private static string? NormalizeFilePath(string? path)
        {
            if (string.IsNullOrWhiteSpace(path))
                return null;
            string unified = path.Trim().Replace('\\', '/');
            while (unified.Contains("//", StringComparison.Ordinal))
                unified = unified.Replace("//", "/", StringComparison.Ordinal);
            return unified;
        }

        private static string? ExtractExecutableFileName(string? executableNameOrPath)
        {
            if (string.IsNullOrWhiteSpace(executableNameOrPath))
                return null;

            string trimmed = executableNameOrPath.Trim();
            int lastSlash = trimmed.LastIndexOfAny(new[] { '/', '\\' });
            string fileName = lastSlash >= 0 ? trimmed.Substring(lastSlash + 1) : trimmed;
            return string.IsNullOrWhiteSpace(fileName) ? null : fileName;
        }

        private static string? StripExeExtension(string? fileName)
        {
            if (string.IsNullOrWhiteSpace(fileName))
                return null;
            return fileName.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)
                ? fileName.Substring(0, fileName.Length - 4)
                : fileName;
        }

        private static GameSessionTrackerOptions CloneOptions(GameSessionTrackerOptions source)
        {
            return new GameSessionTrackerOptions
            {
                PollInterval = source.PollInterval > TimeSpan.Zero ? source.PollInterval : TimeSpan.FromSeconds(1),
                StartupGracePeriod = source.StartupGracePeriod > TimeSpan.Zero ? source.StartupGracePeriod : TimeSpan.FromSeconds(30),
                SteamExitSampleThreshold = Math.Max(1, source.SteamExitSampleThreshold),
                ProcessExitSampleThreshold = Math.Max(1, source.ProcessExitSampleThreshold),
                ProcessExitGracePeriod = source.ProcessExitGracePeriod >= TimeSpan.Zero ? source.ProcessExitGracePeriod : TimeSpan.FromSeconds(3),
                EnableBackgroundPolling = source.EnableBackgroundPolling
            };
        }
    }
}
