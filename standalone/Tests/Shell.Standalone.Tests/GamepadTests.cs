using System;
using System.Collections.Generic;
using ModularShell.Standalone;
using Xunit;

namespace Shell.Standalone.Tests
{
    public sealed class GamepadTests
    {
        private sealed class FakeControllerDevice
        {
            public int InstanceId { get; }
            public IntPtr Handle { get; }
            public string Name { get; }
            public bool IsGameController { get; set; } = true;
            public Dictionary<int, byte> Buttons { get; } = new Dictionary<int, byte>();
            public Dictionary<int, short> Axes { get; } = new Dictionary<int, short>();
            public int OpenCalls { get; set; }
            public int CloseCalls { get; set; }

            public FakeControllerDevice(int instanceId, IntPtr handle, string name)
            {
                InstanceId = instanceId;
                Handle = handle;
                Name = name;
            }
        }

        private sealed class FakeSdlNative : ISdlNative
        {
            private readonly List<FakeControllerDevice> devicesByIndex = new List<FakeControllerDevice>();
            private readonly Dictionary<IntPtr, FakeControllerDevice> devicesByHandle = new Dictionary<IntPtr, FakeControllerDevice>();
            private readonly Queue<SdlDeviceEvent> pendingEvents = new Queue<SdlDeviceEvent>();
            private int nextInstanceId = 1;
            private long nextHandle = 0x1000;

            public bool InitResult { get; set; } = true;
            public Exception InitException { get; set; }
            public int InitCalls { get; private set; }
            public int QuitCalls { get; private set; }

            public FakeControllerDevice AddDevice(string name, bool isGameController = true, bool emitAddedEvent = false)
            {
                var device = new FakeControllerDevice(nextInstanceId++, new IntPtr(nextHandle += 0x10), name)
                {
                    IsGameController = isGameController
                };
                int index = devicesByIndex.Count;
                devicesByIndex.Add(device);
                devicesByHandle[device.Handle] = device;
                if (emitAddedEvent)
                {
                    pendingEvents.Enqueue(new SdlDeviceEvent(SdlDeviceEventKind.Added, index));
                }
                return device;
            }

            public void QueueAddedEventFor(FakeControllerDevice device)
            {
                int index = devicesByIndex.IndexOf(device);
                if (index >= 0)
                {
                    pendingEvents.Enqueue(new SdlDeviceEvent(SdlDeviceEventKind.Added, index));
                }
            }

            public void RemoveDevice(FakeControllerDevice device)
            {
                devicesByIndex.Remove(device);
                pendingEvents.Enqueue(new SdlDeviceEvent(SdlDeviceEventKind.Removed, device.InstanceId));
            }

            public bool InitGameController()
            {
                InitCalls++;
                if (InitException != null) throw InitException;
                return InitResult;
            }

            public void Quit()
            {
                QuitCalls++;
            }

            public void PumpAndReadEvents(out SdlDeviceEvent[] events)
            {
                if (pendingEvents.Count == 0)
                {
                    events = Array.Empty<SdlDeviceEvent>();
                    return;
                }
                events = pendingEvents.ToArray();
                pendingEvents.Clear();
            }

            public int NumJoysticks() => devicesByIndex.Count;

            public bool IsGameController(int deviceIndex)
            {
                return deviceIndex >= 0 && deviceIndex < devicesByIndex.Count && devicesByIndex[deviceIndex].IsGameController;
            }

            public IntPtr OpenController(int deviceIndex)
            {
                if (deviceIndex < 0 || deviceIndex >= devicesByIndex.Count) return IntPtr.Zero;
                var device = devicesByIndex[deviceIndex];
                if (!device.IsGameController) return IntPtr.Zero;
                device.OpenCalls++;
                return device.Handle;
            }

            public void CloseController(IntPtr controller)
            {
                if (devicesByHandle.TryGetValue(controller, out var device))
                {
                    device.CloseCalls++;
                }
            }

            public int GetInstanceId(IntPtr controller)
            {
                return devicesByHandle.TryGetValue(controller, out var device) ? device.InstanceId : -1;
            }

            public byte GetButton(IntPtr controller, int button)
            {
                if (devicesByHandle.TryGetValue(controller, out var device) && device.Buttons.TryGetValue(button, out byte val))
                    return val;
                return 0;
            }

            public short GetAxis(IntPtr controller, int axis)
            {
                if (devicesByHandle.TryGetValue(controller, out var device) && device.Axes.TryGetValue(axis, out short val))
                    return val;
                return 0;
            }

            public string GetControllerName(IntPtr controller)
            {
                return devicesByHandle.TryGetValue(controller, out var device) ? device.Name : null;
            }
        }

        private sealed class FakeGamepadTarget : IGamepadInputTarget
        {
            public bool ExternalGamepadOwned { get; private set; }
            public List<ushort> ReceivedButtons { get; } = new List<ushort>();
            public int ClearCalls { get; private set; }
            public ushort CurrentButtons { get; private set; }

            public void SetExternalGamepadOwned(bool owned)
            {
                ExternalGamepadOwned = owned;
                if (!owned) ClearController();
            }

            public void ReceiveGamepadButtons(ushort buttons)
            {
                CurrentButtons = buttons;
                ReceivedButtons.Add(buttons);
            }

            public void ClearController()
            {
                ClearCalls++;
                CurrentButtons = 0;
            }
        }

        // =========================================================================
        // C3.1: 标准按键映射、左摇杆正负方向与死区、方向长按 350ms+120ms 连发、多手柄合并与热插拔
        // =========================================================================

        [Theory]
        [InlineData(SdlButtonMap.ButtonA, GamepadButtons.A, "accept")]
        [InlineData(SdlButtonMap.ButtonB, GamepadButtons.B, "back")]
        [InlineData(SdlButtonMap.ButtonX, GamepadButtons.X, "trailer")]
        [InlineData(SdlButtonMap.ButtonY, GamepadButtons.Y, "settings")]
        [InlineData(SdlButtonMap.ButtonStart, GamepadButtons.Start, "settings")]
        [InlineData(SdlButtonMap.ButtonLeftShoulder, GamepadButtons.LeftShoulder, "previousPage")]
        [InlineData(SdlButtonMap.ButtonRightShoulder, GamepadButtons.RightShoulder, "nextPage")]
        [InlineData(SdlButtonMap.ButtonDPadUp, GamepadButtons.Up, "up")]
        [InlineData(SdlButtonMap.ButtonDPadDown, GamepadButtons.Down, "down")]
        [InlineData(SdlButtonMap.ButtonDPadLeft, GamepadButtons.Left, "left")]
        [InlineData(SdlButtonMap.ButtonDPadRight, GamepadButtons.Right, "right")]
        public void SdlButtonMapAndStateMachine_MapsAllStandardButtonsToExpectedBitmasksAndActions(
            int sdlButton, ushort expectedBitmask, string expectedAction)
        {
            ushort mapped = SdlButtonMap.MapButton(sdlButton);
            Assert.Equal(expectedBitmask, mapped);

            var sm = new GamepadStateMachine();
            var fired = new List<string>();
            sm.Action += fired.Add;

            var t0 = new DateTime(2026, 6, 1, 10, 0, 0, DateTimeKind.Utc);
            string returned = sm.Process(mapped, t0);
            Assert.Equal(expectedAction, returned);
            Assert.Equal(new[] { expectedAction }, fired);

            // 未映射按钮返回 0 且不触发动作
            Assert.Equal((ushort)0, SdlButtonMap.MapButton(99));
        }

        [Fact]
        public void SdlButtonMap_LeftStick_RespectsDeadzoneAndInvertedSdlYAxis()
        {
            // 死区边界 ±16000 内（含边界）不应触发
            Assert.Equal((ushort)0, SdlButtonMap.MapLeftStick(0, 0));
            Assert.Equal((ushort)0, SdlButtonMap.MapLeftStick(16000, 16000));
            Assert.Equal((ushort)0, SdlButtonMap.MapLeftStick(-16000, -16000));
            Assert.Equal((ushort)0, SdlButtonMap.MapLeftStick(15999, -15999));

            // 严格超过 ±16000 才触发；注意 SDL2 Y 轴向上为负、向下为正
            Assert.Equal(GamepadButtons.Left, SdlButtonMap.MapLeftStick(-16001, 0));
            Assert.Equal(GamepadButtons.Right, SdlButtonMap.MapLeftStick(16001, 0));
            Assert.Equal(GamepadButtons.Up, SdlButtonMap.MapLeftStick(0, -16001));
            Assert.Equal(GamepadButtons.Down, SdlButtonMap.MapLeftStick(0, 16001));

            // 斜向同时置位
            Assert.Equal((ushort)(GamepadButtons.Left | GamepadButtons.Up), SdlButtonMap.MapLeftStick(-24000, -24000));
            Assert.Equal((ushort)(GamepadButtons.Right | GamepadButtons.Down), SdlButtonMap.MapLeftStick(24000, 24000));
        }

        [Fact]
        public void GamepadStateMachine_DirectionRepeatUses350msDelayAnd120msInterval_NonDirectionEdgeOnly()
        {
            var sm = new GamepadStateMachine();
            var actions = new List<(int Ms, string Action)>();
            var t0 = new DateTime(2026, 6, 1, 10, 0, 0, DateTimeKind.Utc);

            void Step(int ms, ushort buttons)
            {
                string act = sm.Process(buttons, t0.AddMilliseconds(ms));
                if (act != null) actions.Add((ms, act));
            }

            // 长按右方向：0ms 边沿触发，349ms 不触发，350ms 首次连发，469ms 不触发，470ms 二次连发，590ms 三次连发
            Step(0, GamepadButtons.Right);
            Step(200, GamepadButtons.Right);
            Step(349, GamepadButtons.Right);
            Step(350, GamepadButtons.Right);
            Step(469, GamepadButtons.Right);
            Step(470, GamepadButtons.Right);
            Step(590, GamepadButtons.Right);
            Step(600, 0); // 松开

            Assert.Equal(
                new[] { (0, "right"), (350, "right"), (470, "right"), (590, "right") },
                actions);

            // 非方向键（A）长按不连发，松开后再按才再次触发
            actions.Clear();
            Step(700, GamepadButtons.A);
            Step(1100, GamepadButtons.A);
            Step(1500, GamepadButtons.A);
            Step(1600, 0);
            Step(1650, GamepadButtons.A);

            Assert.Equal(new[] { (700, "accept"), (1650, "accept") }, actions);

            // Reset 清零旧状态后，同一按键立即作为新边沿触发
            actions.Clear();
            sm.Reset();
            Assert.Equal((ushort)0, sm.CurrentButtons);
            Step(1700, GamepadButtons.A);
            Assert.Equal(new[] { (1700, "accept") }, actions);
        }

        [Fact]
        public void SdlGamepadManager_MergesMultipleControllers_DualSenseAndXbox()
        {
            var native = new FakeSdlNative();
            var dualSense = native.AddDevice("PS5 DualSense Wireless Controller");
            var xbox = native.AddDevice("Xbox Wireless Controller");

            using var manager = new SdlGamepadManager(native);
            Assert.True(manager.IsAvailable);
            Assert.False(manager.ShouldFallbackToXInput);
            Assert.Equal(2, manager.ConnectedCount);
            Assert.Contains("PS5 DualSense Wireless Controller", manager.GetConnectedControllerNames());
            Assert.Contains("Xbox Wireless Controller", manager.GetConnectedControllerNames());

            // DualSense 按下交叉键(A) + 左摇杆上推(Y=-25000)，Xbox 按下 RB
            dualSense.Buttons[SdlButtonMap.ButtonA] = 1;
            dualSense.Axes[SdlButtonMap.AxisLeftY] = -25000;
            xbox.Buttons[SdlButtonMap.ButtonRightShoulder] = 1;

            var t0 = new DateTime(2026, 6, 1, 10, 0, 0, DateTimeKind.Utc);
            var (hasActive, buttons) = manager.Poll(t0);
            Assert.True(hasActive);
            Assert.Equal((ushort)(GamepadButtons.A | GamepadButtons.Up | GamepadButtons.RightShoulder), buttons);

            // 拔出 Xbox 后 DualSense 仍保持活跃并继续读取按键
            native.RemoveDevice(xbox);
            var (stillActive, remainingButtons) = manager.Poll(t0.AddMilliseconds(40));
            Assert.True(stillActive);
            Assert.Equal(1, manager.ConnectedCount);
            Assert.Equal((ushort)(GamepadButtons.A | GamepadButtons.Up), remainingButtons);
            Assert.Equal(xbox.OpenCalls, xbox.CloseCalls);
        }

        [Fact]
        public void SdlGamepadManager_HotPlugAddAndRemove_ClearsStateOnFullDisconnectToPreventStuckKeys()
        {
            var native = new FakeSdlNative();
            // 添加一个非 GameController 的普通设备，应被忽略
            native.AddDevice("Generic Flight Stick", isGameController: false);

            using var manager = new SdlGamepadManager(native);
            Assert.True(manager.IsAvailable);
            Assert.Equal(0, manager.ConnectedCount);

            var t0 = new DateTime(2026, 6, 1, 10, 0, 0, DateTimeKind.Utc);
            var initial = manager.Poll(t0);
            Assert.False(initial.HasActiveControllers);
            Assert.Equal((ushort)0, initial.Buttons);

            // 热插拔接入 DualSense
            var dualSense = native.AddDevice("DualSense Wireless Controller", isGameController: true, emitAddedEvent: true);
            dualSense.Buttons[SdlButtonMap.ButtonDPadRight] = 1;

            var actions = new List<string>();
            manager.Action += actions.Add;

            var afterPlug = manager.Poll(t0.AddMilliseconds(40));
            Assert.True(afterPlug.HasActiveControllers);
            Assert.Equal(GamepadButtons.Right, afterPlug.Buttons);
            Assert.Equal(1, manager.ConnectedCount);
            Assert.Equal(new[] { "right" }, actions);

            // 模拟 SDL2 重复派发同设备 Added 事件（对称计数，不得误关句柄）
            native.QueueAddedEventFor(dualSense);
            var afterDupAdded = manager.Poll(t0.AddMilliseconds(80));
            Assert.True(afterDupAdded.HasActiveControllers);
            Assert.Equal(1, manager.ConnectedCount);
            Assert.Equal(0, dualSense.CloseCalls);

            // 按住方向键期间突然拔出手柄 -> 关闭全部打开次数并自动清零状态机防卡键
            native.RemoveDevice(dualSense);
            var afterUnplug = manager.Poll(t0.AddMilliseconds(120));
            Assert.False(afterUnplug.HasActiveControllers);
            Assert.Equal((ushort)0, afterUnplug.Buttons);
            Assert.Equal(0, manager.ConnectedCount);
            Assert.Equal((ushort)0, manager.LastButtons);
            Assert.Equal((ushort)0, manager.StateMachine.CurrentButtons);
            Assert.Equal(dualSense.OpenCalls, dualSense.CloseCalls);

            // 超过 350ms 后再次轮询不得出现任何卡键连发
            actions.Clear();
            var afterWait = manager.Poll(t0.AddMilliseconds(600));
            Assert.False(afterWait.HasActiveControllers);
            Assert.Empty(actions);
        }

        // =========================================================================
        // C3.2: SDL 不可用/初始化失败安全回退 XInput；SDL 活跃时抑制 XInput 并在断连/失活时清除
        // =========================================================================

        [Fact]
        public void SdlGamepadManager_MissingOrFailedNative_MarksFallbackWithoutThrowing()
        {
            // 场景 1: native 为 null（缺少 SDL2.dll）
            using (var missing = new SdlGamepadManager(null))
            {
                Assert.False(missing.IsAvailable);
                Assert.True(missing.ShouldFallbackToXInput);
                Assert.False(string.IsNullOrWhiteSpace(missing.Diagnostic));
                var poll = missing.Poll(DateTime.UtcNow);
                Assert.False(poll.HasActiveControllers);
                Assert.Equal((ushort)0, poll.Buttons);
            }

            // 场景 2: InitGameController 返回 false
            var failedInit = new FakeSdlNative { InitResult = false };
            using (var manager = new SdlGamepadManager(failedInit))
            {
                Assert.False(manager.IsAvailable);
                Assert.True(manager.ShouldFallbackToXInput);
                Assert.False(string.IsNullOrWhiteSpace(manager.Diagnostic));
                Assert.Equal(1, failedInit.InitCalls);
            }
            Assert.Equal(0, failedInit.QuitCalls);

            // 场景 3: InitGameController 抛出底层加载异常
            var throwingNative = new FakeSdlNative { InitException = new DllNotFoundException("SDL2.dll missing") };
            using (var manager = new SdlGamepadManager(throwingNative))
            {
                Assert.False(manager.IsAvailable);
                Assert.True(manager.ShouldFallbackToXInput);
                Assert.Contains("SDL2.dll missing", manager.Diagnostic);
            }
            Assert.Equal(0, throwingNative.QuitCalls);
        }

        [Fact]
        public void GamepadPollCoordinator_SuppressesXInputWhenSdlActive_ClearsOnPauseAndDisconnect_AndFallsBackWhenUnavailable()
        {
            var t0 = new DateTime(2026, 6, 1, 10, 0, 0, DateTimeKind.Utc);

            // 1) SDL 不可用：不抑制 XInput，不抢占 ShellControl
            var fallbackTarget = new FakeGamepadTarget();
            using (var fallbackCoord = new GamepadPollCoordinator(new SdlGamepadManager(null), fallbackTarget, enableSdlGamepad: true))
            {
                Assert.False(fallbackCoord.IsSdlActive);
                Assert.True(fallbackCoord.IsXInputFallback);
                Assert.False(fallbackTarget.ExternalGamepadOwned);

                fallbackCoord.SetWindowActive(true);
                fallbackCoord.Tick(t0);
                Assert.Empty(fallbackTarget.ReceivedButtons);
            }

            // 2) 配置关闭 EnableSdlGamepad：即使 SDL 可用也不抑制 XInput
            var disabledNative = new FakeSdlNative();
            var disabledTarget = new FakeGamepadTarget();
            using (var disabledCoord = new GamepadPollCoordinator(new SdlGamepadManager(disabledNative), disabledTarget, enableSdlGamepad: false))
            {
                Assert.False(disabledCoord.IsSdlActive);
                Assert.True(disabledCoord.IsXInputFallback);
                Assert.False(disabledTarget.ExternalGamepadOwned);
            }

            // 3) SDL 可用且启用：立即抑制 XInput；激活+非游戏会话才推送；失活/忙碌/全部断开立即 ClearController
            var activeNative = new FakeSdlNative();
            var ps5 = activeNative.AddDevice("DualSense");
            ps5.Buttons[SdlButtonMap.ButtonDPadLeft] = 1;
            var activeTarget = new FakeGamepadTarget();

            using (var activeCoord = new GamepadPollCoordinator(new SdlGamepadManager(activeNative), activeTarget, enableSdlGamepad: true))
            {
                Assert.True(activeCoord.IsSdlActive);
                Assert.False(activeCoord.IsXInputFallback);
                Assert.True(activeTarget.ExternalGamepadOwned);

                // 窗口未激活时不推送
                activeCoord.Tick(t0);
                Assert.Empty(activeTarget.ReceivedButtons);

                // 窗口激活后正常推送
                activeCoord.SetWindowActive(true);
                activeCoord.Tick(t0.AddMilliseconds(40));
                Assert.Equal(new[] { GamepadButtons.Left }, activeTarget.ReceivedButtons);
                Assert.Equal(GamepadButtons.Left, activeTarget.CurrentButtons);

                // 进入游戏运行会话 -> 立即清除状态并暂停推送
                int clearsBeforeBusy = activeTarget.ClearCalls;
                activeCoord.SetGameSessionBusy(true);
                Assert.True(activeTarget.ClearCalls > clearsBeforeBusy);
                Assert.Equal((ushort)0, activeTarget.CurrentButtons);

                activeCoord.Tick(t0.AddMilliseconds(80));
                Assert.Single(activeTarget.ReceivedButtons);

                // 游戏退出 -> 恢复推送
                activeCoord.SetGameSessionBusy(false);
                activeCoord.Tick(t0.AddMilliseconds(120));
                Assert.Equal(2, activeTarget.ReceivedButtons.Count);

                // 窗口失活 -> 立即清除状态并暂停推送
                int clearsBeforeDeactivate = activeTarget.ClearCalls;
                activeCoord.SetWindowActive(false);
                Assert.True(activeTarget.ClearCalls > clearsBeforeDeactivate);
                Assert.Equal((ushort)0, activeTarget.CurrentButtons);

                // 重新激活后拔出手柄 -> 自动调用 ClearController 清除保持按键
                activeCoord.SetWindowActive(true);
                activeCoord.Tick(t0.AddMilliseconds(160));
                Assert.Equal(GamepadButtons.Left, activeTarget.CurrentButtons);

                int clearsBeforeUnplug = activeTarget.ClearCalls;
                activeNative.RemoveDevice(ps5);
                activeCoord.Tick(t0.AddMilliseconds(200));
                Assert.True(activeTarget.ClearCalls > clearsBeforeUnplug);
                Assert.Equal((ushort)0, activeTarget.CurrentButtons);
                // SDL 驱动仍在线等待热插拔，保持抑制 XInput
                Assert.True(activeTarget.ExternalGamepadOwned);
            }

            // Dispose 后释放所有控制器、取消 XInput 抑制并调用 SDL_Quit
            Assert.False(activeTarget.ExternalGamepadOwned);
            Assert.Equal(ps5.OpenCalls, ps5.CloseCalls);
            Assert.Equal(1, activeNative.QuitCalls);
        }
    }
}
