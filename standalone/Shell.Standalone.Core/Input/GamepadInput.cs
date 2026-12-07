using System;
using System.Collections.Generic;

namespace ModularShell.Standalone
{
    /// <summary>与现有 ControllerInput 完全一致的统一手柄按键位掩码定义。</summary>
    public static class GamepadButtons
    {
        public const ushort Up = 1;
        public const ushort Down = 2;
        public const ushort Left = 4;
        public const ushort Right = 8;
        public const ushort DirectionMask = Up | Down | Left | Right;
        public const ushort Start = 0x10;
        public const ushort LeftShoulder = 0x100;
        public const ushort RightShoulder = 0x200;
        public const ushort A = 0x1000;
        public const ushort B = 0x2000;
        public const ushort X = 0x4000;
        public const ushort Y = 0x8000;
        public const ushort SettingsMask = Y | Start;
    }

    /// <summary>纯手柄状态机：350ms 首次方向重复延迟、120ms 方向连续连发、其余按键仅在按下边沿触发。</summary>
    public sealed class GamepadStateMachine
    {
        public const int InitialRepeatDelayMs = 350;
        public const int RepeatIntervalMs = 120;

        private ushort previous;
        private DateTime repeatAt = DateTime.MinValue;

        public event Action<string>? Action;

        public ushort CurrentButtons => previous;

        /// <summary>清除旧按键与重复计时，防止离开界面或断连后残留卡键。</summary>
        public void Reset()
        {
            previous = 0;
            repeatAt = DateTime.MinValue;
        }

        /// <summary>根据当前位掩码与时间戳计算应触发的导航/控制动作。</summary>
        public string? Process(ushort buttons, DateTime now)
        {
            ushort pressed = (ushort)(buttons & ~previous);
            if (buttons != previous)
            {
                repeatAt = now.AddMilliseconds(InitialRepeatDelayMs);
            }
            else if ((buttons & GamepadButtons.DirectionMask) != 0 && now >= repeatAt)
            {
                pressed |= (ushort)(buttons & GamepadButtons.DirectionMask);
                repeatAt = now.AddMilliseconds(RepeatIntervalMs);
            }

            previous = buttons;

            string? action = ResolveAction(pressed);
            if (action != null)
            {
                Action?.Invoke(action);
            }

            return action;
        }

        private static string? ResolveAction(ushort pressed)
        {
            if ((pressed & GamepadButtons.Left) != 0) return "left";
            if ((pressed & GamepadButtons.Right) != 0) return "right";
            if ((pressed & GamepadButtons.Up) != 0) return "up";
            if ((pressed & GamepadButtons.Down) != 0) return "down";
            if ((pressed & GamepadButtons.A) != 0) return "accept";
            if ((pressed & GamepadButtons.B) != 0) return "back";
            if ((pressed & GamepadButtons.X) != 0) return "trailer";
            if ((pressed & GamepadButtons.LeftShoulder) != 0) return "previousPage";
            if ((pressed & GamepadButtons.RightShoulder) != 0) return "nextPage";
            if ((pressed & GamepadButtons.SettingsMask) != 0) return "settings";
            return null;
        }
    }

    /// <summary>将 SDL2 标准 GameController 按钮与左摇杆映射为统一位掩码。</summary>
    public static class SdlButtonMap
    {
        // SDL_GameControllerButton 枚举值
        public const int ButtonA = 0;
        public const int ButtonB = 1;
        public const int ButtonX = 2;
        public const int ButtonY = 3;
        public const int ButtonStart = 6;
        public const int ButtonLeftShoulder = 9;
        public const int ButtonRightShoulder = 10;
        public const int ButtonDPadUp = 11;
        public const int ButtonDPadDown = 12;
        public const int ButtonDPadLeft = 13;
        public const int ButtonDPadRight = 14;

        // SDL_GameControllerAxis 枚举值
        public const int AxisLeftX = 0;
        public const int AxisLeftY = 1;

        /// <summary>左摇杆死区阈值（严格超过 ±16000 才触发，与 XInput ControllerInput 一致）。</summary>
        public const short AxisDeadzone = 16000;

        public static readonly int[] TrackedButtons =
        {
            ButtonA,
            ButtonB,
            ButtonX,
            ButtonY,
            ButtonStart,
            ButtonLeftShoulder,
            ButtonRightShoulder,
            ButtonDPadUp,
            ButtonDPadDown,
            ButtonDPadLeft,
            ButtonDPadRight
        };

        /// <summary>映射单个 SDL_GameControllerButton 枚举值到统一位掩码。</summary>
        public static ushort MapButton(int sdlButton)
        {
            switch (sdlButton)
            {
                case ButtonA: return GamepadButtons.A;
                case ButtonB: return GamepadButtons.B;
                case ButtonX: return GamepadButtons.X;
                case ButtonY: return GamepadButtons.Y;
                case ButtonStart: return GamepadButtons.Start;
                case ButtonLeftShoulder: return GamepadButtons.LeftShoulder;
                case ButtonRightShoulder: return GamepadButtons.RightShoulder;
                case ButtonDPadUp: return GamepadButtons.Up;
                case ButtonDPadDown: return GamepadButtons.Down;
                case ButtonDPadLeft: return GamepadButtons.Left;
                case ButtonDPadRight: return GamepadButtons.Right;
                default: return 0;
            }
        }

        /// <summary>映射左摇杆 XY 轴到方向位掩码。注意 SDL2 中 Y 轴向上为负、向下为正。</summary>
        public static ushort MapLeftStick(short leftX, short leftY, short deadzone = AxisDeadzone)
        {
            ushort mask = 0;
            if (leftX < -deadzone) mask |= GamepadButtons.Left;
            if (leftX > deadzone) mask |= GamepadButtons.Right;
            if (leftY < -deadzone) mask |= GamepadButtons.Up;
            if (leftY > deadzone) mask |= GamepadButtons.Down;
            return mask;
        }

        /// <summary>读取单个 SDL2 控制器的全部关注按键与左摇杆状态并合并为位掩码。</summary>
        public static ushort ReadControllerButtons(ISdlNative native, IntPtr controller)
        {
            if (native == null || controller == IntPtr.Zero)
                return 0;

            ushort mask = 0;
            for (int i = 0; i < TrackedButtons.Length; i++)
            {
                int button = TrackedButtons[i];
                if (native.GetButton(controller, button) != 0)
                {
                    mask |= MapButton(button);
                }
            }

            short leftX = native.GetAxis(controller, AxisLeftX);
            short leftY = native.GetAxis(controller, AxisLeftY);
            mask |= MapLeftStick(leftX, leftY);
            return mask;
        }
    }

    public enum SdlDeviceEventKind
    {
        None = 0,
        Added = 1,
        Removed = 2
    }

    public readonly struct SdlDeviceEvent
    {
        public SdlDeviceEventKind Kind { get; }

        /// <summary>Added 时为 joystick deviceIndex；Removed 时为 joystick instanceId。</summary>
        public int Which { get; }

        public SdlDeviceEvent(SdlDeviceEventKind kind, int which)
        {
            Kind = kind;
            Which = which;
        }
    }

    /// <summary>SDL2 GameController 原生调用抽象，用于与平台无关的单元测试和热插拔管理。</summary>
    public interface ISdlNative
    {
        bool InitGameController();
        void Quit();
        void PumpAndReadEvents(out SdlDeviceEvent[] events);
        int NumJoysticks();
        bool IsGameController(int deviceIndex);
        IntPtr OpenController(int deviceIndex);
        void CloseController(IntPtr controller);
        int GetInstanceId(IntPtr controller);
        byte GetButton(IntPtr controller, int button);
        short GetAxis(IntPtr controller, int axis);
        string? GetControllerName(IntPtr controller);
    }

    /// <summary>管理 SDL2 控制器生命周期、热插拔与多手柄状态合并；初始化失败时不抛异常并标记回退 XInput。</summary>
    public sealed class SdlGamepadManager : IDisposable
    {
        private sealed class ControllerSlot
        {
            public IntPtr Handle { get; }
            public string Name { get; }
            public int OpenCount { get; set; }

            public ControllerSlot(IntPtr handle, string name)
            {
                Handle = handle;
                Name = name;
                OpenCount = 1;
            }
        }

        private readonly ISdlNative? native;
        private readonly Dictionary<int, ControllerSlot> controllers = new Dictionary<int, ControllerSlot>();
        private readonly GamepadStateMachine stateMachine = new GamepadStateMachine();
        private bool initialized;
        private bool disposed;
        private bool hadActiveControllers;
        private ushort lastButtons;

        public bool IsAvailable { get; private set; }
        public bool ShouldFallbackToXInput => !IsAvailable;
        public string? Diagnostic { get; private set; }
        public int ConnectedCount => controllers.Count;
        public ushort LastButtons => lastButtons;
        public GamepadStateMachine StateMachine => stateMachine;

        public event Action<string>? Action
        {
            add => stateMachine.Action += value;
            remove => stateMachine.Action -= value;
        }

        public SdlGamepadManager(ISdlNative? native)
        {
            this.native = native;
            if (native == null)
            {
                IsAvailable = false;
                Diagnostic = "未检测到 SDL2 原生绑定，已回退 XInput。";
                return;
            }

            try
            {
                if (!native.InitGameController())
                {
                    IsAvailable = false;
                    Diagnostic = "SDL2 游戏控制器子系统初始化失败，已回退 XInput。";
                    return;
                }

                initialized = true;
                IsAvailable = true;
                ScanExistingControllers();
            }
            catch (Exception ex)
            {
                IsAvailable = false;
                Diagnostic = "SDL2 初始化异常，已回退 XInput：" + ex.Message;
            }
        }

        public IReadOnlyList<string> GetConnectedControllerNames()
        {
            var names = new List<string>(controllers.Count);
            foreach (var slot in controllers.Values)
            {
                names.Add(slot.Name);
            }
            return names;
        }

        /// <summary>泵取热插拔事件并合并所有已连接控制器的按键位掩码；全部断开时自动清零状态防卡键。</summary>
        public (bool HasActiveControllers, ushort Buttons) Poll(DateTime now)
        {
            if (disposed || !IsAvailable || native == null)
                return (false, 0);

            try
            {
                native.PumpAndReadEvents(out SdlDeviceEvent[] events);
                bool anyRemoved = false;
                if (events != null)
                {
                    for (int i = 0; i < events.Length; i++)
                    {
                        SdlDeviceEvent ev = events[i];
                        if (ev.Kind == SdlDeviceEventKind.Added)
                        {
                            TryOpenController(ev.Which);
                        }
                        else if (ev.Kind == SdlDeviceEventKind.Removed)
                        {
                            if (TryCloseControllerByInstanceId(ev.Which))
                                anyRemoved = true;
                        }
                    }
                }

                if (controllers.Count == 0)
                {
                    if (anyRemoved || hadActiveControllers || lastButtons != 0)
                    {
                        Reset();
                    }

                    hadActiveControllers = false;
                    return (false, 0);
                }

                ushort combined = 0;
                foreach (var slot in controllers.Values)
                {
                    combined |= SdlButtonMap.ReadControllerButtons(native, slot.Handle);
                }

                hadActiveControllers = true;
                lastButtons = combined;
                stateMachine.Process(combined, now);
                return (true, combined);
            }
            catch (Exception ex)
            {
                Diagnostic = "SDL2 轮询异常：" + ex.Message;
                Reset();
                hadActiveControllers = false;
                return (false, 0);
            }
        }

        /// <summary>清除当前按键与方向连发状态。</summary>
        public void Reset()
        {
            lastButtons = 0;
            stateMachine.Reset();
        }

        public void Dispose()
        {
            if (disposed)
                return;

            disposed = true;
            IsAvailable = false;
            Reset();
            hadActiveControllers = false;

            if (native != null)
            {
                foreach (var slot in controllers.Values)
                {
                    CloseSlotHandles(slot);
                }
                controllers.Clear();

                if (initialized)
                {
                    initialized = false;
                    try { native.Quit(); } catch { }
                }
            }
            else
            {
                controllers.Clear();
            }
        }

        private void ScanExistingControllers()
        {
            if (native == null)
                return;

            int count = native.NumJoysticks();
            for (int deviceIndex = 0; deviceIndex < count; deviceIndex++)
            {
                TryOpenController(deviceIndex);
            }
        }

        private void TryOpenController(int deviceIndex)
        {
            if (native == null || deviceIndex < 0 || !native.IsGameController(deviceIndex))
                return;

            IntPtr handle = native.OpenController(deviceIndex);
            if (handle == IntPtr.Zero)
                return;

            int instanceId = native.GetInstanceId(handle);
            if (instanceId < 0)
            {
                try { native.CloseController(handle); } catch { }
                return;
            }

            if (controllers.TryGetValue(instanceId, out ControllerSlot? existing))
            {
                if (existing.Handle == handle)
                {
                    // SDL_GameControllerOpen 对已打开设备会递增内部引用计数，记录次数以便拔出或释放时对称关闭。
                    existing.OpenCount++;
                }
                else
                {
                    try { native.CloseController(handle); } catch { }
                }
                return;
            }

            string name = native.GetControllerName(handle) ?? ("Controller #" + instanceId);
            controllers[instanceId] = new ControllerSlot(handle, name);
        }

        private bool TryCloseControllerByInstanceId(int instanceId)
        {
            if (!controllers.TryGetValue(instanceId, out ControllerSlot? slot))
                return false;

            controllers.Remove(instanceId);
            CloseSlotHandles(slot);
            return true;
        }

        private void CloseSlotHandles(ControllerSlot slot)
        {
            if (native == null || slot.Handle == IntPtr.Zero)
                return;

            int closeTimes = slot.OpenCount > 0 ? slot.OpenCount : 1;
            for (int i = 0; i < closeTimes; i++)
            {
                try { native.CloseController(slot.Handle); } catch { }
            }
        }
    }

    /// <summary>手柄宿主向 UI 控件（ShellControl）推送输入与管理 XInput 互斥的抽象目标。</summary>
    public interface IGamepadInputTarget
    {
        void SetExternalGamepadOwned(bool owned);
        void ReceiveGamepadButtons(ushort buttons);
        void ClearController();
    }

    /// <summary>协调 SDL2 轮询与窗口激活、游戏会话忙碌以及 XInput 回退策略的可测试协调器。</summary>
    public sealed class GamepadPollCoordinator : IDisposable
    {
        private readonly SdlGamepadManager manager;
        private readonly IGamepadInputTarget target;
        private bool windowActive;
        private bool gameSessionBusy;
        private bool hadActiveInput;
        private bool disposed;

        public bool IsSdlActive { get; }
        public bool IsXInputFallback => !IsSdlActive;
        public bool CanPoll => !disposed && IsSdlActive && windowActive && !gameSessionBusy;
        public SdlGamepadManager Manager => manager;

        public GamepadPollCoordinator(SdlGamepadManager manager, IGamepadInputTarget target, bool enableSdlGamepad)
        {
            this.manager = manager ?? throw new ArgumentNullException(nameof(manager));
            this.target = target ?? throw new ArgumentNullException(nameof(target));

            IsSdlActive = enableSdlGamepad && manager.IsAvailable;
            // 仅当 SDL2 可用且启用时抑制内部 XInput 轮询；否则保持未抑制，让 XInput 无缝接管。
            this.target.SetExternalGamepadOwned(IsSdlActive);
        }

        public void SetWindowActive(bool active)
        {
            if (disposed)
                return;

            windowActive = active;
            if (!windowActive && IsSdlActive)
            {
                PauseAndClear();
            }
        }

        public void SetGameSessionBusy(bool busy)
        {
            if (disposed)
                return;

            gameSessionBusy = busy;
            if (gameSessionBusy && IsSdlActive)
            {
                PauseAndClear();
            }
        }

        public void Tick(DateTime now)
        {
            if (disposed || !IsSdlActive)
                return;

            if (!windowActive || gameSessionBusy)
            {
                if (hadActiveInput)
                {
                    PauseAndClear();
                }
                return;
            }

            (bool hasActive, ushort buttons) = manager.Poll(now);
            if (hasActive)
            {
                hadActiveInput = true;
                target.ReceiveGamepadButtons(buttons);
            }
            else if (hadActiveInput)
            {
                hadActiveInput = false;
                manager.Reset();
                target.ClearController();
            }
        }

        public void Dispose()
        {
            if (disposed)
                return;

            disposed = true;
            if (IsSdlActive)
            {
                hadActiveInput = false;
                target.ClearController();
                target.SetExternalGamepadOwned(false);
            }

            manager.Dispose();
        }

        private void PauseAndClear()
        {
            hadActiveInput = false;
            manager.Reset();
            target.ClearController();
        }
    }
}
