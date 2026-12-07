using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Threading;
using ModularShell.PlayniteIntegration;

namespace ModularShell.Standalone
{
    /// <summary>按绝对路径动态加载 SDL2.dll 的 Windows 原生绑定，支持 DualSense 蓝牙/有线与 Xbox 热插拔。</summary>
    public sealed class WinSdlNative : ISdlNative, IDisposable
    {
        private const uint LoadLibrarySearchDllLoadDir = 0x00000100;
        private const uint LoadLibrarySearchDefaultDirs = 0x00001000;
        private const uint SdlInitGameController = 0x00002000;
        private const uint SdlControllerDeviceAdded = 0x653;
        private const uint SdlControllerDeviceRemoved = 0x654;
        private const int MaxEventsPerPoll = 256;

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr LoadLibraryEx(string lpFileName, IntPtr hFile, uint dwFlags);

        [DllImport("kernel32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool FreeLibrary(IntPtr hModule);

        [DllImport("kernel32.dll", CharSet = CharSet.Ansi, ExactSpelling = true, SetLastError = true)]
        private static extern IntPtr GetProcAddress(IntPtr hModule, string procName);

        [StructLayout(LayoutKind.Explicit, Size = 64)]
        private struct SdlRawEvent
        {
            [FieldOffset(0)] public uint Type;
            [FieldOffset(4)] public uint Timestamp;
            [FieldOffset(8)] public int Which;
        }

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate int SdlSetHintDelegate(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string name,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string value);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate int SdlInitDelegate(uint flags);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate void SdlQuitDelegate();

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate int SdlPollEventDelegate(out SdlRawEvent ev);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate int SdlNumJoysticksDelegate();

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate int SdlIsGameControllerDelegate(int joystickIndex);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate IntPtr SdlGameControllerOpenDelegate(int joystickIndex);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate void SdlGameControllerCloseDelegate(IntPtr gamecontroller);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate IntPtr SdlGameControllerGetJoystickDelegate(IntPtr gamecontroller);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate int SdlJoystickInstanceIdDelegate(IntPtr joystick);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate byte SdlGameControllerGetButtonDelegate(IntPtr gamecontroller, int button);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate short SdlGameControllerGetAxisDelegate(IntPtr gamecontroller, int axis);

        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate IntPtr SdlGameControllerNameDelegate(IntPtr gamecontroller);

        private IntPtr moduleHandle;
        private bool sdlInitialized;
        private bool disposed;

        private SdlSetHintDelegate sdlSetHint;
        private SdlInitDelegate sdlInit;
        private SdlQuitDelegate sdlQuit;
        private SdlPollEventDelegate sdlPollEvent;
        private SdlNumJoysticksDelegate sdlNumJoysticks;
        private SdlIsGameControllerDelegate sdlIsGameController;
        private SdlGameControllerOpenDelegate sdlGameControllerOpen;
        private SdlGameControllerCloseDelegate sdlGameControllerClose;
        private SdlGameControllerGetJoystickDelegate sdlGameControllerGetJoystick;
        private SdlJoystickInstanceIdDelegate sdlJoystickInstanceId;
        private SdlGameControllerGetButtonDelegate sdlGameControllerGetButton;
        private SdlGameControllerGetAxisDelegate sdlGameControllerGetAxis;
        private SdlGameControllerNameDelegate sdlGameControllerName;

        public bool IsLoaded { get; private set; }
        public string LoadedPath { get; private set; }
        public string LoadDiagnostic { get; private set; }

        public WinSdlNative(string baseDirectory = null)
        {
            TryLoadLibrary(baseDirectory);
        }

        private void TryLoadLibrary(string baseDirectory)
        {
            try
            {
                string dllPath = FindSdl2LibraryPath(baseDirectory);
                if (dllPath == null)
                {
                    LoadDiagnostic = "未在应用目录找到 SDL2.dll，已回退 XInput。";
                    return;
                }

                IntPtr handle = LoadLibraryEx(dllPath, IntPtr.Zero, LoadLibrarySearchDllLoadDir | LoadLibrarySearchDefaultDirs);
                if (handle == IntPtr.Zero)
                {
                    int err = Marshal.GetLastWin32Error();
                    LoadDiagnostic = "加载 SDL2.dll 失败（Win32 错误 " + err + "），已回退 XInput。";
                    return;
                }

                moduleHandle = handle;
                LoadedPath = dllPath;

                if (!BindSymbols())
                {
                    FreeLibrarySafe();
                    LoadedPath = null;
                    return;
                }

                IsLoaded = true;
            }
            catch (Exception ex)
            {
                FreeLibrarySafe();
                LoadedPath = null;
                LoadDiagnostic = "动态加载 SDL2.dll 异常，已回退 XInput：" + ex.Message;
            }
        }

        private static string FindSdl2LibraryPath(string baseDirectory)
        {
            var roots = new List<string>(2);
            if (!string.IsNullOrWhiteSpace(baseDirectory))
                roots.Add(Path.GetFullPath(baseDirectory));

            string appBase = AppContext.BaseDirectory;
            if (!string.IsNullOrWhiteSpace(appBase))
            {
                string fullAppBase = Path.GetFullPath(appBase);
                if (roots.Count == 0 || !string.Equals(roots[0].TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar),
                    fullAppBase.TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar),
                    StringComparison.OrdinalIgnoreCase))
                {
                    roots.Add(fullAppBase);
                }
            }

            foreach (string root in roots)
            {
                string runtimeCandidate = Path.GetFullPath(Path.Combine(root, "runtimes", "win-x64", "native", "SDL2.dll"));
                if (File.Exists(runtimeCandidate))
                    return runtimeCandidate;

                string siblingCandidate = Path.GetFullPath(Path.Combine(root, "SDL2.dll"));
                if (File.Exists(siblingCandidate))
                    return siblingCandidate;
            }

            return null;
        }

        private bool BindSymbols()
        {
            sdlSetHint = GetDelegate<SdlSetHintDelegate>("SDL_SetHint");
            sdlInit = GetDelegate<SdlInitDelegate>("SDL_Init");
            sdlQuit = GetDelegate<SdlQuitDelegate>("SDL_Quit");
            sdlPollEvent = GetDelegate<SdlPollEventDelegate>("SDL_PollEvent");
            sdlNumJoysticks = GetDelegate<SdlNumJoysticksDelegate>("SDL_NumJoysticks");
            sdlIsGameController = GetDelegate<SdlIsGameControllerDelegate>("SDL_IsGameController");
            sdlGameControllerOpen = GetDelegate<SdlGameControllerOpenDelegate>("SDL_GameControllerOpen");
            sdlGameControllerClose = GetDelegate<SdlGameControllerCloseDelegate>("SDL_GameControllerClose");
            sdlGameControllerGetJoystick = GetDelegate<SdlGameControllerGetJoystickDelegate>("SDL_GameControllerGetJoystick");
            sdlJoystickInstanceId = GetDelegate<SdlJoystickInstanceIdDelegate>("SDL_JoystickInstanceID");
            sdlGameControllerGetButton = GetDelegate<SdlGameControllerGetButtonDelegate>("SDL_GameControllerGetButton");
            sdlGameControllerGetAxis = GetDelegate<SdlGameControllerGetAxisDelegate>("SDL_GameControllerGetAxis");
            sdlGameControllerName = GetDelegate<SdlGameControllerNameDelegate>("SDL_GameControllerName");

            if (sdlSetHint == null || sdlInit == null || sdlQuit == null || sdlPollEvent == null
                || sdlNumJoysticks == null || sdlIsGameController == null || sdlGameControllerOpen == null
                || sdlGameControllerClose == null || sdlGameControllerGetJoystick == null || sdlJoystickInstanceId == null
                || sdlGameControllerGetButton == null || sdlGameControllerGetAxis == null || sdlGameControllerName == null)
            {
                if (string.IsNullOrWhiteSpace(LoadDiagnostic))
                    LoadDiagnostic = "SDL2.dll 缺少必需的 GameController 导出符号，已回退 XInput。";
                return false;
            }

            return true;
        }

        private T GetDelegate<T>(string procName) where T : Delegate
        {
            IntPtr proc = GetProcAddress(moduleHandle, procName);
            if (proc == IntPtr.Zero)
            {
                LoadDiagnostic = "SDL2.dll 缺少导出符号 " + procName + "，已回退 XInput。";
                return null;
            }
            return Marshal.GetDelegateForFunctionPointer<T>(proc);
        }

        public bool InitGameController()
        {
            if (disposed || !IsLoaded)
                return false;

            // 开启 PS5 DualSense / PS4 HIDAPI 与无 SDL 窗口前台事件读取（WPF 窗口由宿主自行控制焦点门控）。
            sdlSetHint("SDL_JOYSTICK_HIDAPI", "1");
            sdlSetHint("SDL_JOYSTICK_HIDAPI_PS5", "1");
            sdlSetHint("SDL_JOYSTICK_HIDAPI_PS4", "1");
            sdlSetHint("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
            sdlSetHint("SDL_XINPUT_ENABLED", "1");

            if (sdlInit(SdlInitGameController) != 0)
            {
                LoadDiagnostic = "SDL_Init(SDL_INIT_GAMECONTROLLER) 失败，已回退 XInput。";
                return false;
            }

            sdlInitialized = true;
            return true;
        }

        public void Quit()
        {
            if (!IsLoaded || !sdlInitialized)
                return;

            sdlInitialized = false;
            try { sdlQuit(); } catch { }
        }

        public void PumpAndReadEvents(out SdlDeviceEvent[] events)
        {
            if (disposed || !IsLoaded || !sdlInitialized)
            {
                events = Array.Empty<SdlDeviceEvent>();
                return;
            }

            List<SdlDeviceEvent> collected = null;
            for (int i = 0; i < MaxEventsPerPoll; i++)
            {
                if (sdlPollEvent(out SdlRawEvent raw) == 0)
                    break;

                if (raw.Type == SdlControllerDeviceAdded)
                {
                    if (collected == null) collected = new List<SdlDeviceEvent>();
                    collected.Add(new SdlDeviceEvent(SdlDeviceEventKind.Added, raw.Which));
                }
                else if (raw.Type == SdlControllerDeviceRemoved)
                {
                    if (collected == null) collected = new List<SdlDeviceEvent>();
                    collected.Add(new SdlDeviceEvent(SdlDeviceEventKind.Removed, raw.Which));
                }
            }

            events = collected != null ? collected.ToArray() : Array.Empty<SdlDeviceEvent>();
        }

        public int NumJoysticks()
        {
            if (disposed || !IsLoaded || !sdlInitialized) return 0;
            int count = sdlNumJoysticks();
            return count > 0 ? count : 0;
        }

        public bool IsGameController(int deviceIndex)
        {
            if (disposed || !IsLoaded || !sdlInitialized || deviceIndex < 0) return false;
            return sdlIsGameController(deviceIndex) != 0;
        }

        public IntPtr OpenController(int deviceIndex)
        {
            if (disposed || !IsLoaded || !sdlInitialized || deviceIndex < 0) return IntPtr.Zero;
            return sdlGameControllerOpen(deviceIndex);
        }

        public void CloseController(IntPtr controller)
        {
            if (disposed || !IsLoaded || !sdlInitialized || controller == IntPtr.Zero) return;
            sdlGameControllerClose(controller);
        }

        public int GetInstanceId(IntPtr controller)
        {
            if (disposed || !IsLoaded || !sdlInitialized || controller == IntPtr.Zero) return -1;
            IntPtr joystick = sdlGameControllerGetJoystick(controller);
            if (joystick == IntPtr.Zero) return -1;
            return sdlJoystickInstanceId(joystick);
        }

        public byte GetButton(IntPtr controller, int button)
        {
            if (disposed || !IsLoaded || !sdlInitialized || controller == IntPtr.Zero) return 0;
            return sdlGameControllerGetButton(controller, button);
        }

        public short GetAxis(IntPtr controller, int axis)
        {
            if (disposed || !IsLoaded || !sdlInitialized || controller == IntPtr.Zero) return 0;
            return sdlGameControllerGetAxis(controller, axis);
        }

        public string GetControllerName(IntPtr controller)
        {
            if (disposed || !IsLoaded || !sdlInitialized || controller == IntPtr.Zero) return null;
            IntPtr ptr = sdlGameControllerName(controller);
            return ptr != IntPtr.Zero ? Marshal.PtrToStringUTF8(ptr) : null;
        }

        public void Dispose()
        {
            if (disposed)
                return;

            disposed = true;
            Quit();
            IsLoaded = false;
            FreeLibrarySafe();
        }

        private void FreeLibrarySafe()
        {
            if (moduleHandle != IntPtr.Zero)
            {
                IntPtr handle = moduleHandle;
                moduleHandle = IntPtr.Zero;
                try { FreeLibrary(handle); } catch { }
            }
        }
    }

    /// <summary>WPF 宿主层手柄轮询适配器：40ms 定时泵取 SDL2 输入并推送至 ShellControl，缺失时平滑回退 XInput。</summary>
    public sealed class SdlGamepadHost : IDisposable
    {
        private sealed class ShellControlGamepadTarget : IGamepadInputTarget
        {
            private readonly ShellControl control;

            public ShellControlGamepadTarget(ShellControl control)
            {
                this.control = control;
            }

            public void SetExternalGamepadOwned(bool owned)
            {
                control.SetExternalGamepadOwned(owned);
            }

            public void ReceiveGamepadButtons(ushort buttons)
            {
                control.ReceiveGamepadButtons(buttons);
            }

            public void ClearController()
            {
                control.ClearController();
            }
        }

        private readonly WinSdlNative winNative;
        private readonly GamepadPollCoordinator coordinator;
        private readonly DispatcherTimer pollTimer;
        private bool disposed;

        public bool IsSdlActive => coordinator.IsSdlActive;
        public bool IsXInputFallback => coordinator.IsXInputFallback;
        public string Diagnostic { get; }

        public SdlGamepadHost(ShellControl shellControl, StandaloneSettings settings, string baseDirectory = null)
        {
            if (shellControl == null)
                throw new ArgumentNullException(nameof(shellControl));

            bool enableSdl = settings == null || settings.EnableSdlGamepad;
            SdlGamepadManager manager;
            if (enableSdl)
            {
                winNative = new WinSdlNative(baseDirectory);
                manager = new SdlGamepadManager(winNative.IsLoaded ? (ISdlNative)winNative : null);
                Diagnostic = !manager.IsAvailable && !string.IsNullOrWhiteSpace(winNative.LoadDiagnostic)
                    ? winNative.LoadDiagnostic
                    : manager.Diagnostic;
            }
            else
            {
                manager = new SdlGamepadManager(null);
                Diagnostic = "配置已关闭 SDL2 通用手柄支持，使用内置 XInput。";
            }

            coordinator = new GamepadPollCoordinator(manager, new ShellControlGamepadTarget(shellControl), enableSdl);
            pollTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(40) };
            pollTimer.Tick += OnPollTick;
        }

        public void SetWindowActive(bool active)
        {
            if (disposed)
                return;

            coordinator.SetWindowActive(active);
            SyncTimerState();
            if (coordinator.CanPoll)
            {
                coordinator.Tick(DateTime.UtcNow);
            }
        }

        public void SetGameSessionBusy(bool busy)
        {
            if (disposed)
                return;

            coordinator.SetGameSessionBusy(busy);
            SyncTimerState();
        }

        private void OnPollTick(object sender, EventArgs e)
        {
            if (disposed)
                return;

            coordinator.Tick(DateTime.UtcNow);
        }

        private void SyncTimerState()
        {
            if (coordinator.CanPoll)
            {
                if (!pollTimer.IsEnabled)
                    pollTimer.Start();
            }
            else
            {
                if (pollTimer.IsEnabled)
                    pollTimer.Stop();
            }
        }

        public void Dispose()
        {
            if (disposed)
                return;

            disposed = true;
            pollTimer.Stop();
            pollTimer.Tick -= OnPollTick;
            coordinator.Dispose();
            if (winNative != null)
                winNative.Dispose();
        }
    }
}
