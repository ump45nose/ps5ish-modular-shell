# 硬件遥测与控制阶段 1

- 范围：按 `.spec/stage-1.md` W1.1 实现 shell-core → shell-win → src-tauri 后端接线；前端留给阶段 2。
- 关键决定：真实 ETW Present 统计，ADL2/NVML 系统库只读传感器，IPolicyConfig 三角色切换及回读回滚；新增三个可选采样字段，保持现有契约兼容。
- 验收：C1.1 帧率数学、PID 排除、权限错误及 trace 清理；C1.2 RX 6800 XT 传感器与 ETW 实测；C1.3 音频无害能力探测及 mock 事务；C1.4 fmt、clippy、workspace 测试。
- 环境：Windows PowerShell；Cargo target 固定为 `<build-dir>\ps5ish-hardware\target`；保留用户运行中的 ModularShell.Console.exe，single_instance 留给关口；真实音频默认输出只读。
- 交付：功能分支 `feat/hardware-telemetry-control` 提交，不合并，阶段 2 统一收口。
- 进度：阶段完成。初版提交 `9b70f3c` 后，独立审阅的 R1–R5 及 pending 过期回收均修复并复核关闭。项目登记文件缺失，保持单个实现代理。
- 审阅补足：按 PID/交换链或窗口隔离 Present 流，优先当前目标窗口 PID 的主要流；provider 优先级限于同一呈现目标。能力探测与实际启动串行化；删除不需要的 Vista COM 回退；会话身份变化时复用既有 reconciliation 重绑采样。
- 设计侧确认：主 GPU 是 Windows 主显示输出对应的 DXGI 适配器，按 vendor/LUID 与 D3DKMT PCI BDF 匹配 ADL/NVML；允许现有 windows crate 增加 `Wdk_Graphics_Direct3D` feature，不新增 crate 或公共 IPC。
- 验证：workspace 回归 349 通过／12 忽略；修复后 shell-win 143 通过／14 忽略、system 8 通过，追加回收修复后 ETW 10 通过／3 忽略；最终 fmt、workspace clippy 与受影响集成 5 项通过。日志在 `.spec/runs/stage-1/`。
- 实机：5 项只读探测通过，主 AMD GPU `0a:00.0` 为 37°C／39W／792 RPM／18%；ETW stop/Drop 后无会话，音频默认端点未改变。
- 留给阶段 2 关口：保留 PID 6412 用户应用，跳过 single_instance 与新版本 UI 启动；真实游戏非空 FPS、实际音频切换待用户在场联调。NVIDIA 无本机硬件，未实测。
