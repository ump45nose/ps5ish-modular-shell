# SOFALUD（Windows 主机外壳）

SOFALUD（原 Modular Shell Console）是与旧 standalone、Playnite 共存的独立 Windows 主机外壳程序。为保留现有工程部署入口与用户数据兼容，可执行入口仍为 `ModularShell.Console.exe`；本机安装在 `<project>\artifacts\console\ModularShell.Console.exe`。目录中的 `installer` 另含标准用户 NSIS 安装包（`SOFALUD_<version>_x64-setup.exe`），可选用该安装方式；不要同时启动两份。安装目录应完整保留清单、`runtimes` 与安装包。

运行需要 Windows 10/11 x64、标准用户会话和 Microsoft Edge WebView2 Evergreen Runtime。安装包不携带或下载 WebView2，缺失时先安装 Runtime；正常运行无需开发服务器、Node、Rust、.NET Runtime 或联网下载应用资源。游戏、媒体服务及其他在线功能各自仍可能需要网络。

## 构建与更新

在 Windows 原生 PowerShell 5.1 或 7 中执行，不要从 WSL 调用 Linux 工具链。需要官方用户级 Rustup 的 MSVC x64 工具链、`x86_64-pc-windows-msvc` 目标、rustfmt 和 clippy、Visual Studio MSVC x64 构建工具及 Windows SDK、Node 24 和 Corepack。项目固定 pnpm 10.34.9，脚本使用锁定的 Tauri CLI 2.12.6；首次准备依赖可能联网。

```powershell
# 在仓库根目录，默认发布到本仓库 artifacts\console
powershell.exe -NoProfile -File .\scripts\build-console.ps1

# 在本机工作树构建，发布到工作树收口后仍保留的主工作区
powershell.exe -NoProfile -File .\scripts\build-console.ps1 -OutputRoot '<project>\artifacts\console'
```

入口执行冻结依赖安装、UI 类型检查及静态构建、Rust 格式检查、clippy、工作区测试、Release EXE 和 NSIS 构建，验证 SDL2、文件白名单及 SHA-256，再发布并回读。成功退出码为 0；失败为非 0，按错误信息处理。更新前退出 Console；脚本拒绝未知文件、占用文件、不安全路径和重解析点。更新失败时会尝试恢复原安装；若错误指出恢复失败，保留错误中列出的同级备份，排除占用或权限问题后再恢复，勿删除该备份。发布验证成功后，若旧备份清理失败，脚本报告警告并保留已验证的新安装；清理可能已部分完成，不应将该备份恢复为完整安装。不要把个人文件放在安装目录。

## 数据、输入、架构边界与能力

架构采用严格单向端口适配器分层：`shell-core`（纯领域与端口 Trait，零 Win32 依赖）← `shell-win`（Windows 原生适配器，含 `ReplaceFileW` 原子写、SDL2/XInput、会话追踪、WASAPI、显示/HDR、截屏与 WebView2 生命周期）← `src-tauri`（单实例 `AppCoordinator` 唯一写入编排、`WindowOrchestrator` 双窗口串行挂起与 `ms-media://` 有界流式协议）← `console/ui`（演化自 `design/` 的离线 React 静态前端）。

应用领域数据位于 `%LocalAppData%\ModularShell\console\`，与安装路径分离；Edge WebView2 浏览器运行期缓存独立位于 `%LocalAppData%\com.modularshell.console\EBWebView`（隔离测试或备份时两者需区分）。首次使用时，迁移从旧 standalone 数据只读导入；原数据与旧程序保留。若出现恢复待办，先按界面提示重试，不要直接删除数据目录。

支持最多 4 支手柄（1P–4P 热插拔）。系统或 Steam 等软件可能同时响应 Guide 键，遇竞争时：**游戏前台**使用全局热键 `Ctrl+Alt+Home`（`Ctrl+Alt+P` 如未被其他软件占用亦可用）或手柄组合键 `View+Menu` 呼出控制中心；**外壳前台且非文本/屏幕键盘输入时**可用键盘 `Q` 呼出控制中心，方向键/WASD 导航、Enter 确认、Esc 返回、F10 打开选项。F11 窗口化切换仅在调试构建提供，Release 默认全屏。

标准用户能力边界：显示模式和 HDR 取决于设备与驱动；VRR 采用跳转 Windows 系统设置；默认音频输出支持控制中心与设置页通过标准用户 `IPolicyConfig` 直接切换并做写后回读校验（失败自动回退并保留系统设置跳转）；游戏真实 FPS / 帧时间 / 1% Low 通过 Windows ETW（DXGI/DxgKrnl Present 实时会话，需当前用户位于 `Performance Log Users` 组，零注入并严格排除外壳自身进程）采集；GPU 温度、功耗与风扇按主显示输出适配器 PCI BDF 动态加载官方 System32 驱动库（AMD `atiadlxx.dll` / NVIDIA `nvml.dll`）采集，不可用时诚实显示未知不以宿主帧率或假值冒充。

多平台账号与游戏资讯：设置页支持 Steam、PlayStation (PSN)、Xbox Live 与 Epic Games 四平台内嵌 WebView2 官方登录与 DPAPI 加密持久化；PSN 游玩与原生白金/金/银/铜奖杯仅进入跨平台「奖杯柜」（支持按平台筛选），不混入 PC 首页/游戏库；Epic/Xbox 云端记录合并入游戏库并接入奖杯柜；主页 `HomeHub` 展示 Steam 官方社区更新公告（「更新与新闻」卡片 + 双栏手柄图文阅读器，插图走 `ms-media://` 本地缓存）与「DLC 与追加内容」卡片。

已知遗留与体验说明：Windows 外部物理按键触发睡眠的睡前准备（`PBT_APMSUSPEND`）暂未接线（电源菜单睡眠与唤醒对账已闭环）；缺失 WebView2 Runtime 的自定义弹窗提示未实测；全新安装默认 `scanSteam = false`（需在 9 步向导第 6 步开启）；后端存储汇总在部分盘符上同时返回 `\\?\` 与盘符路径（前端已去重）。

## 故障处理

启动失败时先确认 WebView2 Runtime、Windows x64 环境和安装目录完整；不要单独移动 EXE 或替换 SDL2。运行构建脚本可重新验证并安装完整目录。若提示未知文件或文件占用，先确认并自行处理该文件、关闭占用程序后重试；脚本不会强制结束外壳或游戏。涉及显示或游戏恢复的待办应按应用内提示处理。

## 验证与待验收项

2026-11-28 对上述持久安装目录进行了有限启动检查：以 `C:\Windows\Temp` 为工作目录启动 Release 程序，观察到响应中的进程、主窗口标题和句柄，且该进程加载了安装目录中的 `runtimes\win-x64\native\SDL2.dll`。首次使用真实默认 LocalAppData 时生成了迁移记录和空的系统事件日志；记录中的导入来源为空。未对旧数据做逐文件前后哈希，不能据此证明旧数据完整不变。该次启动后为清理测试进程执行了强制结束，随后确认主进程和记录的 WebView 子进程已不存在；正常退出和资源恢复尚未验证。

此前构建与打包验证覆盖了冻结依赖、UI 类型检查和静态构建、Rust fmt、clippy、工作区测试、Release EXE/NSIS 构建，以及包清单、哈希和安装回读；工作区测试中有 9 项原有忽略项。这些是构建与自动化测试证据，不能代替已安装程序的真实交互验收。启动时没有断网，未验证离线启动。

完整自动化验证（245 项通过、9 项需交互硬件测试默认忽略、4/4 清单哈希匹配）、架构审核结论及 13 项需用户在场/物理设备的手动验收清单（G01–G13），详见 [关口全量验收报告](plans/rust-console-shell-acceptance.md)。

### Emby 网页入口

在 Emby 设置中填写服务器的 HTTPS 地址并保存，再进入影视 → Emby。地址默认留空；未配置时入口会提示先配置。网页会话保存在本机。
