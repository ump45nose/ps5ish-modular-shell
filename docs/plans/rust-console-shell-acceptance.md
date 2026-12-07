# Rust Console Shell 关口全量验收

结论：**指定自动化验证全部通过，安装清单 4/4 文件匹配；S1–S10 完整关口尚未完成，暂不签发全量通过。** 主要缺口是当前 Release 的界面/游戏全链路及真实数据、物理设备和系统状态操作；不是将不可执行的检查判作产品功能失败。

- 日期：2026-11-28，Windows 主机 `<host>`。
- 验收工作区：`<project>`；分支 `main`；提交 `d44f7f70324d47859316c7bed93e96f7db1549fd`；开始时工作树干净。
- 范围：指定 Rust/前端自动化验证、持久安装清单全部文件的 SHA-256、S1–S10、规格与长期文档列出的关口待验收项。
- 只读证据：`<project>.worktrees\rust-console-shell\.spec\` 的需求、架构、阶段划分、阶段 1–6 总结及 `smoke.md`；主工作区 `docs/console.md`。
- 事实来源：[需求/S1–S10](<project>.worktrees/rust-console-shell/.spec/requirements.md)、[概要设计](<project>.worktrees/rust-console-shell/.spec/architecture.md)、[阶段与关口清单](<project>.worktrees/rust-console-shell/.spec/stages.md)、[运行与验收说明](<project>/docs/console.md)，以及后文列出的阶段总结和冒烟证据。
- 决定：历史阶段实测、当前提交自动化、当前安装实测分别记录；进程响应不等于界面渲染成功；默认忽略测试不计通过；无法执行的场景写明条件与动作，不伪造通过。
- 边界：只修改本报告，不修改业务源码、只读规格或安装产物，不做 Git 提交；当前环境检查不改变真实电源、网络、显示或用户游戏状态。
- 验收标准：自动化全部通过且清单全部文件匹配；S1–S10 按需求写明的真实条件完成，或明确列为待手动验收。自动化通过本身不足以判定完整关口通过。

进度：规格、阶段证据和关口清单已核对；指定自动化、清单校验和当前环境可安全执行的检查已完成；S1–S10 及 G01–G13 的剩余项已逐条列明。仅本报告为新增版本控制文件，未修改业务源码、锁文件或持久安装目录，也未提交。

## 当前提交自动化验证

首次直接执行：格式检查退出 0；Clippy 与工作区测试因 Tauri 构建资源 `console/target/bundle-resources/runtimes/win-x64/native/SDL2.dll` 不存在而在构建阶段失败（测试退出 101，未进入用例执行）；前端构建因依赖未安装、找不到 `tsc` 而退出 1。恢复 SDL 后、生成 UI dist 前，Clippy 还因 `console/ui/dist` 缺失失败。这些是未准备工作区的构建前置问题，本轮没有改源码来绕过。

按项目既有构建顺序完成准备（依赖安装与资源下载可联网；后续 Clippy/测试使用 `--offline`）：

1. 当前进程 PATH 补入正式用户安装的 `%USERPROFILE%\.cargo\bin`。
2. 在 `console/ui/` 执行 `corepack pnpm@10.34.9 install --frozen-lockfile`，退出 0，没有改锁文件。
3. 按 [SDL2 恢复脚本](<project>/scripts/restore-sdl2.ps1) 执行 `-OutputRoot console/target/bundle-resources`，退出 0；脚本从官方 SDL2 2.32.4 源恢复 DLL/许可并校验 SHA-256，写入忽略的生成资源。
4. 完成前端 build 生成静态 dist 后，完整复跑下表四项命令。没有设置 `TAURI_CONFIG` 绕过正式配置，没有运行会覆盖安装目录的完整发布入口。

| 工作目录 | 指定命令 | 最终退出码/结果 | 实测耗时 | 日志 |
|---|---|---|---|---|
| `console/` | `cargo fmt --all -- --check` | 0，通过 | 0.611 秒 | [fmt.log](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-auto/fmt.log)（成功时无输出） |
| `console/` | `cargo clippy --offline --workspace --all-targets -- -D warnings` | 0，通过 | 4.779 秒 | [clippy.log](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-auto/clippy.log) |
| `console/` | `cargo test --offline --workspace` | 0，245 通过 / 0 失败 / 9 忽略 | 56.617 秒 | [test.log](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-auto/test.log) |
| `console/ui/` | `corepack pnpm@10.34.9 build` | 0，TypeScript 检查与 Vite 产物生成通过 | 2.019 秒 | [ui-build.log](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-auto/ui-build.log) |

Rust 测试按顶层测试程序汇总：宿主单元/集成测试 101 通过，shell-core 单元/集成测试 45 通过，shell-win 99 通过、9 忽略；3 个 doc-test 分组均无用例。单实例测试派生子进程输出的子测试不重复计数。PowerShell 日志中的 `NativeCommandError` 包装来自原生命令 stderr，不是另一个失败结果；以上以记录的原生命令退出码及测试/编译终态判定。Vite 提示压缩后 chunk 超过 500 kB，属于非致命构建警告，本轮未据此扩大改动范围。

准备和首次失败证据：[pnpm-install.log](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-auto/pnpm-install.log)、[restore-sdl2.log](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-auto/restore-sdl2.log)、[initial-clippy.log](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-auto/initial-clippy.log)、[initial-test.log](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-auto/initial-test.log)、[initial-ui-build.log](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-auto/initial-ui-build.log)。

### 9 项忽略测试

下列均为本轮默认测试实际跳过的 shell-win 用例，**不计通过**。原因来自测试的 ignore 描述；是否具备条件与本次是否执行是两回事。阶段 2 曾显式跑过部分原生测试，不能转记为本轮通过。

| 测试 | 忽略条件/所需环境 |
|---|---|
| `capture::tests::real_display_capture_decodes_and_can_be_discarded` | 可见 Windows 显示器 |
| `capture::tests::real_window_rectangle_captures_composited_screen` | 无保护的可见前台窗口 |
| `display_audio::tests::current_user_can_read_real_audio_devices_and_volume` | Windows 音频输出 |
| `display_audio::tests::reads_current_real_display_configuration` | 活跃 Windows 显示器 |
| `gamepad::tests::real_sdl_binds_all_required_and_optional_symbols` | 独立恢复的 SDL 2.32.4 DLL |
| `installed_apps::tests::current_user_packages_include_real_launchable_entries` | 至少有一个可启动安装包的 Windows 用户配置 |
| `perf::tests::reads_real_gpu_engine_counter` | Windows GPU 性能计数器 |
| `webview_suspend::tests::real_webview_suspend_resume_and_memory_level` | 可用桌面与 WebView2 Runtime |
| `window::tests::visible_overlay_style_switch_does_not_activate_it` | 稳定前台窗口的交互桌面 |

### 持久安装清单

清单 [console-manifest.json](<project>/artifacts/console/console-manifest.json) 的 `schema=1`、`version=0.1.0`、`target=x86_64-pc-windows-msvc`；`builtAtUtc=2026-11-27T22:25:26.0408437Z`。逐文件校验路径位于安装根下、文件存在、大小和实际 SHA-256，4/4 全部匹配。

| 文件 | 实际字节数 | 实际 SHA-256（与清单一致） | 结果 |
|---|---:|---|---|
| [ModularShell.Console.exe](<project>/artifacts/console/ModularShell.Console.exe) | 17,687,040 | `363f2d2684e9c4d39b2cef5484f29375fa5bde887ed5d024ae0b9d00e1aaa78e` | 通过 |
| [NSIS 安装包](<<project>/artifacts/console/installer/Modular Shell Console_0.1.0_x64-setup.exe>) | 5,037,977 | `fea18f65ab2623c7642debfb0d0d82a228350cc30b15507c430f21a614d78531` | 通过 |
| [SDL 许可](<project>/artifacts/console/runtimes/win-x64/native/LICENSE.txt) | 433 | `f17d8919136f9627468b4dffbd7bddd188ef2aaa8ed21914d2107d1c759e99d7` | 通过 |
| [SDL2.dll](<project>/artifacts/console/runtimes/win-x64/native/SDL2.dll) | 1,576,448 | `564306d1d75b9c55fb662a09a5c9ec0f38da06b8815fae841858118bdd9cb599` | 通过 |

本轮复核现存发布产物的完整性，未重新构建 Release/NSIS 或重装；构建/发布/回滚的历史实测见阶段 6 证据。

## 当前环境实测

本轮在 Windows 原生 PowerShell、用户 `<host>\<user>` 下执行，未切换 WSL。具体检查由 `gpt-6.1-sol xhigh` 执行；阶段证据交叉核对由 `gpt-6-luna high` 执行；验收主控负责判断和报告。

1. 从 `C:\Windows\Temp` 启动持久安装的 `ModularShell.Console.exe`，将子进程的 `LOCALAPPDATA`、`TEMP`、`TMP` 指向独立临时目录。数据文件时间为 `2026-11-28 09:47:26 +08:00`；启动后观察约 8 秒，PID `16580` 存活、`Responding=True`、窗口标题为 `Modular Shell Console`、句柄 `2689330`。这些观察只证明进程和窗口创建。
2. 隔离目录生成 `migration.json`（schema 1、`importedSources: []`、无 diagnostics）及空的 `logs/system-events.log`。这是空源初始化结果，不证明真实旧数据迁移成功，也没有本轮对真实用户旧数据逐文件哈希不变的证据。
3. 启动输出出现 `Ctrl+Alt+P hotkey registration failed: 热键已注册。 (0x80070581)`。主热键冲突已复现；备用 `Ctrl+Alt+Home` 的呼出和焦点归还尚未交互验证。
4. 原生 UI 通道返回 `Computer Use native pipe is unavailable: failed to connect native pipe: 系统找不到指定的文件。 (os error 2)`，浏览器 host 同样不可用。本轮未取得画面、AX 树或执行 UI 动作。只能判定本次自动化通道不可用，不能判定 Windows 桌面本身无法交互。
5. `Get-PnpDevice -Class HIDClass -Status OK` 未返回可用设备，不能据此断言物理手柄不存在；当前显示模式、4K120Hz 能力和实际手柄组合未在本轮确证。
6. 测试进程通过终止方式清理，最终 `PID16580=False`，未发现 `ParentProcessId=16580` 的进程。启动期间未记录 WebView2 归属快照，也未读取该 PID 的 SDL2 模块，因此本轮不声称已验证 SDL2 实际加载、WebView2 渲染或所有后代清理。既有 WebView2 进程未被操作。正常退出和退出后设置恢复仍待验。

随后针对模块、单实例和清理三个未覆盖项进行一次补充启动，结果如下（第 6 点的限制仅指第一次启动）：

- 观测时间 `2026-11-28T09:53:34.1349702+08:00` 至 `09:53:43.3886272+08:00`，约 9.25 秒；主 PID `30696` 响应正常，窗口句柄 `395012`，EXE 路径确为持久安装目录。
- `Process.Modules` 实测加载 `<project>\artifacts\console\runtimes\win-x64\native\SDL2.dll`。WebView2 子进程 PID `10736`，父 PID `30696`，运行时版本 `158.0.4370.45`，命令行含 `--webview-exe-name=ModularShell.Console.exe`。这是模块加载/进程归属证据，仍不证明渲染内容。
- 第二份同路径进程 PID `560` 退出码 0，首实例仍存活：单实例的进程侧拦截已实测；已有窗口唤醒、前台焦点和画面没有验证。
- `CloseMainWindow()` 请求后 3 秒仍未退出，随后终止测试主 PID；`2026-11-28T09:56:07.6789077+08:00` 的最终只读核查确认已记录主 PID `30696` 和 WebView2 PID `10736` 都不存在。结果文件早先的 `Remaining recorded primary/children: 1` 是关闭请求后、强制清理前的主进程中间状态，已补充说明，终态见 `cleanup-final.json`。没有将其他 WebView2 实例当作测试子进程清理。窗口关闭请求不是维护退出菜单，因此此结果不能直接判为维护退出缺陷，正常退出仍待验。
- **数据隔离限制**：应用领域数据生成于设置的临时目录，但 WebView2 命令行实际使用 `%USERPROFILE%\AppData\Local\com.modularshell.console\EBWebView`，没有跟随临时 `LOCALAPPDATA`。本轮未手工清理该目录；应用启动可能写入其缓存，未做前后哈希，不能声称用户 WebView2 数据完全隔离或完全未变。该路径观察不等于持久化功能缺陷。

隔离证据文件：

- [migration.json](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-runtime/ModularShell/console/migration.json)
- [system-events.log](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-runtime/ModularShell/console/logs/system-events.log)
- [补充检查 observation.json](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-runtime/module-single-instance-20261128/observation.json)
- [退出与清理观察](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-runtime/module-single-instance-20261128/close-observation.json)
- [补充检查结果](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-runtime/module-single-instance-20261128/results.md)
- [最终清理核查](%USERPROFILE%/AppData/Local/Temp/rust-console-shell-acceptance-20261128-runtime/module-single-instance-20261128/cleanup-final.json)

第一次启动和通道错误的观察来自本轮工具输出，摘要记录于上文；补充检查有上述 JSON/Markdown 证据。未启动真实游戏，未执行断网、电源、显示或音频写入、卸载及真实手柄操作。

## 历史阶段证据及其效力

以下原始关键证据文件已经只读核验存在。阶段 1–5 的测试/宿主对象与当前持久安装必须区分。

| 阶段与提交 | 已有自动测试或阶段实测 | 本轮可采用的结论边界 |
|---|---|---|
| 阶段 1，`7bc1105..747508a` 及后续端口修复 | 核心存储、版本保护、扫描、迁移、奖杯、通知和截图事务离线测试；隔离 CLI 冒烟；工具链/最小 Tauri/NSIS 实验 | 领域和工具链证据，不是正式 UI 或真实 Epic/Xbox/迁移联调；初次记录 41 项不是当前测试总数 |
| 阶段 2，`f63bd3c..46614e6`、`ed4a8e8`、`83f172b` | Windows 文件/进程归属/输入路由等测试；真实 SDL DLL 绑定；导航后 WebView2 隐藏、挂起与恢复；真实显示器/前台窗口合成截图；PDH/DXGI 查询 | 原生适配器实验不等于真实游戏双窗口全链路；9 项默认忽略；硬件写入、手柄组合和真实电源仍留关口 |
| 阶段 3，`ea16498` | 宿主构建、双窗口 Lobby→Overlay→Lobby、IPC/ACL；自建 PNG 设置壁纸后删除，引用清理、媒体 URL 200→404 | 占位页/隔离宿主证据；自建 PNG 不是应用真实截图，未操作真实游戏、电源或测游戏前台资源 |
| 阶段 4，`7b37210..15cc3eb` | 隔离真实 Tauri 宿主走通 Boot/9 步向导/主页；14 款本机 Steam、4 标签、离线拼音、合集/隐藏恢复、AddLocal 磁盘浏览；控制中心、电源菜单、3 秒维护退出防误触 | 开发宿主使用 `TAURI_CONFIG` 指向 UI dist；不能移作当前 Release 的重启持久化、物理手柄、真实游戏和媒体全链路证据 |
| 阶段 5，`836e505..23c0fbf` | 奖杯/档案空态、通知空态；真实 Steam 下载/体积与盘符去重；14 类设置、Key 脱敏、大字重排、夜间滤镜、GameConfig 持久化、性能 4 档 | 无真实奖杯凭据/白金和非空通知；真实桌面截屏返回 `Io`，相册完整链路未验；设置保存不等于真实游戏套用/恢复 |
| 阶段 6，`9e4f135..d44f7f7` | PS5.1/7 Release/NSIS 构建；SDL/许可/清单/哈希/隔离安装；发布故障注入/回滚；最终目录有限启动 | C6.4 的画面和业务链路未验；构建与安装通过不足以判定 S1–S10 通过 |

阶段证据入口：

- [阶段 1 总结](<project>.worktrees/rust-console-shell/.spec/stage-1-summary.md)、[工具链结果](<project>.worktrees/rust-console-shell/.spec/runs/stage-1/toolchain/results.md)、[CLI 冒烟](<project>.worktrees/rust-console-shell/.spec/runs/stage-1/smoke/results.md)、[存储端口修复](<project>.worktrees/rust-console-shell/.spec/runs/stage-1/storage-port-repair.md)、[可空字段端口修复](<project>.worktrees/rust-console-shell/.spec/runs/stage-1/nullable-port-repair.md)。
- [阶段 2 总结](<project>.worktrees/rust-console-shell/.spec/stage-2-summary.md)。
- [阶段 3 总结](<project>.worktrees/rust-console-shell/.spec/stage-3-summary.md)、[测试日志](<project>.worktrees/rust-console-shell/.spec/runs/stage-3/final-test.log)、[IPC 实测](<project>.worktrees/rust-console-shell/.spec/runs/stage-3/recheck-ipc-results.json)、[落盘实测](<project>.worktrees/rust-console-shell/.spec/runs/stage-3/recheck-disk-verification.json)。同目录 `final-fmt.log`、`final-clippy.log`、`final-build.log` 亦存在。
- [阶段 4 总结](<project>.worktrees/rust-console-shell/.spec/stage-4-summary.md)、[冒烟报告](<project>.worktrees/rust-console-shell/.spec/runs/stage-4/smoke-report.json)、[主页截图](<project>.worktrees/rust-console-shell/.spec/runs/stage-4/screenshots/home.png)。
- [阶段 5 总结](<project>.worktrees/rust-console-shell/.spec/stage-5-summary.md)、[冒烟报告](<project>.worktrees/rust-console-shell/.spec/runs/stage-5/smoke-report.json)、[复验报告](<project>.worktrees/rust-console-shell/.spec/runs/stage-5/recheck-report.json)。两阶段的 UI build 日志与截图目录存在。
- [阶段 6 总结](<project>.worktrees/rust-console-shell/.spec/stage-6-summary.md)、[最终构建日志](<project>.worktrees/rust-console-shell/.spec/runs/stage-6/final-build-pwsh7.log)、[发布故障注入脚本](<project>.worktrees/rust-console-shell/.spec/runs/stage-6/w63-publication-check.ps1)、[有限启动记录](<project>.worktrees/rust-console-shell/.spec/runs/stage-6/w6-4-smoke/result.md)、[独立冒烟](<project>.worktrees/rust-console-shell/.spec/smoke.md)。脚本存在和历史总结可佐证当时记录，本轮未重跑发布故障注入或重装 NSIS。

## S1–S10 逐项判定

每条均记录需求动作、已通过证据、当前环境能确认的部分和剩余验收。以下十条完整场景均尚未完成，不能因其中的测试或阶段实测通过而整体打勾。

### S1 首次启动与 9 步向导

- 需求动作/通过标准：启屏任意键后依次完成欢迎与语言、多手柄、显示、音频、网络、游戏平台、扫描、主题、完成，无创建用户；进入主页；重启跳过向导。
- 已通过证据：阶段 4/5 隔离宿主 Boot→9 步 Setup→Home；核心设置和迁移自动化证据。
- 当前实测：持久 Release 创建主窗口并完成空源初始化；没有取得画面或完成任一步向导。
- 待验与原因：恢复 UI 通道后在全新隔离数据根逐步完成、正常退出再启动核对直达主页；当前通道无法操作。真实多手柄确认另需相应设备。原型及开发宿主结果不能代替本次 Release 首次/再次启动。

### S2 主页浏览与沉浸预览

- 需求动作/通过标准：4K 全屏手柄切横条，固定锚点放大 1.5 倍、信息栏/主页卡/白金角标正确；停留依次背景、主题曲、确认首帧后淡入 4K 预告、沉浸退场；任意键恢复。
- 已通过证据：阶段 4 主页、缺封面大标题回退及真实资源加载；没有图片破损或 `ms-media` 503。
- 当前实测：无画面与媒体交互证据。
- 待验与原因：使用真实音乐/4K 预告/白金样本核对顺序、音画、恢复及视觉；在 4K60 与支持 120Hz 的设备分别实测流畅度和 7 秒光带等设计动效。旧记录的 3840×2160、59/60Hz 模式不证明 4K 实际渲染或 120Hz，通过静态截图也不能证明播放/刷新率。

### S3 游戏库整理与本地游戏添加

- 需求动作/通过标准：L1/R1 四标签；来源/类型/排序/离线拼音搜索；合集创建/加入、隐藏/恢复；目录扫描或手柄磁盘浏览添加真实 `.exe`，重启保留。
- 已通过证据：阶段 4 扫描 14 款本机 Steam、四标签、拼音、合集、隐藏恢复及 AddLocal 磁盘浏览；领域扫描/持久化测试。
- 当前实测：没有 UI 动作；不能将磁盘浏览成功解释为真实本地游戏添加后重启保留。
- 待验与原因：在持久 Release 用可用手柄和已确认的本地游戏完成全部动作并重启核对；当前 UI 通道不可用。Epic/Xbox 真实清单和旧 standalone 迁移另见关口清单，缺历史实测不等于本机当前必然没有样本。

### S4 真实游戏、多手柄与挂起/返回大厅

- 需求动作/通过标准：真实 Steam/本地游戏启动后处于前台；main 和空闲 overlay 隐藏挂起、大厅停止导航；主页键返回大厅时游戏继续、首位运行中、预览静音；第二游戏三选一；退出回大厅且总时长/月度/时段统计正确。
- 已通过证据：阶段 2 进程归属/会话测试、独立 WebView2 挂起与恢复；阶段 3 窗口/输入路由测试。均不是本场景真实游戏联调。
- 当前实测：没有启动游戏或进入 `GameForeground`。
- 待验与原因：用户在场选择可运行游戏，记录前台 PID/HWND、两窗口实际挂起态、输入隔离、返回/再进入、第二游戏确认和退出统计；性能叠加关闭时测宿主平均 CPU `<1%`、无高频唤醒，记录内存及测量时长。该指标尚无完整主链路实测，不用无游戏空闲 CPU 代替。多手柄需物理设备，DRM/启动器另需对应平台样本。

### S5 控制中心与电源闭环

- 需求动作/通过标准：Guide/备用组合/前台快捷键呼出，返回游戏、正常关闭及 2 秒强杀确认、Steam/Game Bar 跳转、运行中笔记、1P–4P 状态/震动、音量/输出；电源默认睡眠、运行中关机保护、3 秒维护退出及闲置自动睡眠正确，无切换用户。
- 已通过证据：阶段 4 main↔overlay、快调菜单、无游戏笔记 ACL、电源菜单、3 秒维护退出防误触；阶段 2 URI 映射为单测，没有实际打开 Steam/Game Bar。
- 当前实测：`Ctrl+Alt+P` 已占用；备用热键未操作。没有本次控制中心或正常退出证据。
- 待验与原因：在可操作桌面验证 `Ctrl+Alt+Home`、Guide/`View+Menu` 竞争与焦点归还，真实游戏笔记重启保留、关闭及强杀只作用于已确认归属树。真实手柄、音量和标准用户能力需现场验证；睡眠/唤醒/关机/重启及闲置睡眠会改变系统状态，需用户在场和合适时机，当前未执行。测试游戏/下载活跃时抑制自动睡眠。

### S6 奖杯、白金庆祝与沉浸档案

- 需求动作/通过标准：真实 Steam 凭据脱敏或有效缓存下纵横布局、奖杯柜/白金展柜、铜银金白金 15/30/90/300 与每 600 点一级；12 个月真实历史；后续增量或手动预览触发约 11 秒庆祝并可跳过。
- 已通过证据：核心奖杯/迁移/基线规则测试；阶段 5 路由、等级环/分类、12 个月诚实空态、无白金预览友好提示及 Key 脱敏。
- 当前实测：未读取/配置真实凭据，也未触发真实奖杯或庆祝。
- 待验与原因：需用户已授权的有效账户缓存/凭据和有白金/增量的样本，验证基线不误庆祝、后续解锁通知、布局/等级/真实历史及庆祝计时/跳过。无凭据空态通过不证明真实奖杯路径；不伪造迁移前月份曲线。

### S7 通知、下载与存储

- 需求动作/通过标准：非空通知按类型筛选、读/清除/跳转、游戏中免打扰；真实 Steam 下载更新、磁盘空间/体积排行；按平台官方入口卸载并拦截运行中游戏。
- 已通过证据：通知/存储领域与 IPC 测试；阶段 5 通知空态/筛选、本机 Steam 队列、14 款体积、三盘符去重与 0 MB 显示。
- 当前实测：未操作通知、下载或卸载。
- 待验与原因：需非空真实通知、活跃下载/更新和运行中游戏，验证读态持久化、清除/导航、免打扰、进度及空间统计；卸载先选可安全处理样本、先测试运行中拦截，再验证各平台官方方式。本轮不改变用户游戏安装。盘符前端去重不能证明后端已统一规范化。

### S8 按游戏配置、系统设置与性能叠加

- 需求动作/通过标准：主题、显示模式/刷新率、能力探测 HDR/音频、手柄测试与震动、夜间滤镜、大字重排/高对比/减少动效；单游戏配置启动前快照套用、退出/异常重启恢复；4 档性能层穿透且不抢焦点，不支持指标如实显示。
- 已通过证据：平台查询/事务测试；阶段 5 14 类设置、Key 脱敏、大/特大字无横溢、夜间滤镜、GameConfig 保存、实时采样/4 档及 off 清空。
- 当前实测：未改变显示、音频、主题或按游戏配置，未验证游戏焦点和穿透。
- 待验与原因：在支持设备上记录原值，验证显示/HDR/音量实际写入及失败提示、游戏启动套用、正常退出/受控异常重启恢复；物理手柄测试/震动；双窗口无障碍/夜间滤镜、真实游戏上切档不抢焦点。VRR 与默认输出切换按能力边界跳系统设置；真实 FPS 未取得时显示不可用，NVML 温度/功耗按现有裁定未知，不能以宿主帧率或假数填充。

### S9 截图与相册

- 需求动作/通过标准：控制中心触发后先隐藏交互层，捕获目标游戏窗口/显示器并落盘后闪白；相册筛选、左右查看、设轮播壁纸/游戏背景和删除均持久有效。
- 已通过证据：阶段 2 原生合成截图与 PNG/缩略图；阶段 3 自建 PNG 删除事务、ACL、索引/引用/旧 URL 失效；阶段 5 相册页面加载。
- 当前实测：本轮无应用截图；旧阶段 5 `EnumWindows`/`Io` 和冒烟 `CopyFromScreen` 失败是当时环境结果，不能判定目标桌面功能必然失败。
- 待验与原因：需可操作正常桌面与游戏/显示器，走应用控制中心截屏并检查图中不含控制中心、落盘与闪白顺序、归属/缩略图；相册四类操作及重启持久化。自建 PNG 与原生适配器截图都不能替代完整应用链路。

### S10 离线与异常边界

- 需求动作/通过标准：断网离线提示且缓存奖杯/本地库可用；启动失败可重试/配置/回主页；缺素材大标题；被遮挡时提示切回；二次启动唤醒同一实例。
- 已通过证据：核心损坏/版本/迁移/离线回退、宿主单实例/ACL/错误路径测试；阶段 4 缺封面回退；此前 Release SDL/WebView 加载及隔离初始化。
- 当前实测：本轮有限启动、空源初始化、实际 SDL2 加载和 WebView2 子进程已观察；第二进程退出 0、首实例继续运行，支持进程侧单实例机制通过。热键冲突可见于输出；没有断网、已有窗口唤醒/焦点、失败/遮挡 UI 或正常退出实测。
- 待验与原因：需可操作桌面和已缓存数据，用户在场进行断网/恢复并验证顶栏和缓存；选已知失败配置验三种恢复入口、缺素材及遮挡提示；再开一份验证只唤醒原实例且新进程退出。缺 WebView2 Runtime 时的可操作提示仍是既定遗留项，当前已装 Runtime 的成功启动不能证明该边界通过。

## 合并后的关口待手动验收清单

合并 `stages.md` 五条关口项、`smoke.md` 和 `docs/console.md` 的重复内容后列如下；全部仍待完成。当前环境已经完成的有限启动/清单校验不重复列作待办。

| 编号 | 待验动作与通过证据 | 对应场景/来源 | 需要的条件与本轮不能完成的原因 |
|---|---|---|---|
| G01 | 当前持久 Release 首屏/main+overlay 画面、9 步向导、正常退出/重启跳过、库编辑和本地 `.exe` 重启保留 | S1/S3/S10；阶段 6、独立冒烟、console 文档 | 可操作 UI 通道；本轮管道不可用，进程创建不证明画面 |
| G02 | 真实 Epic/Xbox 清单、平台启动/前台控制；旧 standalone 三类数据迁移，逐文件源哈希不变与重入 | S3/S4/S6/S10；阶段 1/2 | 相应游戏/旧数据样本和账户条件；本轮未确认准备，不能沿用早期“缺样本”断言当前不存在 |
| G03 | DS5/Xbox/Switch Pro 等 1P–4P 槽位、热插拔、电量/连接方式、导航、测试/定向震动；Guide/组合键、热键回退及输入隔离 | S1–S5/S8；阶段 2–4 | 实物手柄和操作界面；PnP 空结果不足以证明设备不存在；备用热键未实测 |
| G04 | 真实 Steam/本地与 DRM/启动器过渡、第二游戏三选一、笔记保存、正常关闭/2 秒强杀安全边界、时长/月度/时段统计 | S4/S5/S10；阶段 2–4 | 用户选定真实游戏、UI 与操作条件；本轮未启动/终止任何用户游戏 |
| G05 | 游戏前台 main 与空闲 overlay 实际挂起、导航停发、回大厅运行中/静音、再回游戏；CPU 平均 <1%、无高频唤醒与内存实测 | S4；阶段 2/3/4、console 文档 | 活跃真实游戏与窗口/性能观测；独立 WebView 实验不代表主链路 |
| G06 | 4K60/120Hz 真实显示、媒体首帧/音频/4K 预告/沉浸恢复、动效视觉、真实 DRM/多显示器焦点和捕获 | S2/S4/S8/S9；阶段 2、console 文档 | 相应刷新率设备、媒体和多显示器/DRM 样本；模式枚举与静态图不能证明实际播放与刷新率 |
| G07 | 控制中心/电源默认睡眠、运行中关机保护、3 秒维护退出、Steam/Game Bar 实际跳转；闲置睡眠及游戏/下载抑制；真实睡眠唤醒/关机/重启、外部睡眠、网络/音频热插拔 | S5/S7/S8；阶段 2–4 | 用户在场、保存其他任务、可改变系统状态的时机；本轮未执行这些动作 |
| G08 | 真实奖杯纵横/筛选、等级/白金展柜、增量/手动预览约 11 秒庆祝与跳过、真实 12 月历史、缓存账户隔离 | S6；阶段 5 | 用户授权的真实凭据/缓存和样本；空态不是有数据验证 |
| G09 | 非空通知筛选/已读/清已读/跳转/重启保留及游戏免打扰；真实下载进度/磁盘统计；各平台安全卸载和运行中禁卸载 | S7；阶段 2/5 | 通知/活跃下载/游戏样本，安全卸载时机；本轮未改用户安装 |
| G10 | 显示/HDR/音量能力探测和写入/回退、按游戏配置套用及正常/异常恢复、主题/无障碍/夜间双窗口、4 档穿透焦点和未知指标提示 | S8；阶段 2/5、console 文档 | 支持硬件、可操作桌面和受控游戏；设置保存不证明系统写入与恢复 |
| G11 | 应用真实截屏隐藏菜单→捕获/落盘→闪白；相册筛选/查看/壁纸/背景/删除与重启持久化 | S9；阶段 2/3/5 | 正常可操作桌面与截图目标；历史沙盒失败，本轮无画面通道 |
| G12 | 真实断网/可达性变化/恢复、离线顶栏与缓存；失败/遮挡 UI、第二实例唤醒和正常退出恢复 | S10；阶段 3/6、独立冒烟、console 文档 | 用户在场允许改变网络及可操作 UI；网络接口事件不等于端到端可达性 |
| G13 | Windows 存储突然断电后的目录项/备份持久性与恢复 | S3/S8/S10；阶段 1/2 | 可牺牲的隔离数据和受控故障环境；原子替换/故障注入测试不能代替物理断电，本轮不切断用户系统 |

## 已知遗留与证据矛盾

- 当前真实 Git HEAD/分支已确认 `main@d44f7f7`，因此阶段 6 总结中的“未合并”是旧状态；`stages.md` 表格仍写阶段 6“进行中”，日志却写“通过/已合入”，记录未同步。关于产品验收，具体 C6.4、独立冒烟和 `docs/console.md` 均明确交互未验，不能从进度日志的“通过”推导全量通过。
- 阶段 3 总结仍写“有问题交回”，阶段日志后续判通过；应保留总结所述风险的证据边界，而不是把它们视为已复验修复。阶段 1 可空端口修复小节有字面问号损坏，具体含义以其独立修复证据及当前自动测试为准。
- `requirements.md` 的工具链缺失旧风险已经由 P1 和阶段 1 解决；P1–P5 成立仍只表示工具链/接口/只读前提，不表示 S1–S10 成立。
- `smoke.md` 将失败原因概括为“无头/非交互桌面”过强；本轮复现的是自动化管道不可用。采用 `docs/console.md` 更严格的表述，不将白屏/黑屏未知解释为应用已失败或已正常显示。
- 既定产品遗留：外部 `PBT_APMSUSPEND` 睡前准备未接线；缺 WebView2 Runtime 的可操作启动提示未证明；新装默认 `scanSteam=false` 需向导第 6 步开启；空搜索键盘附近文案位置；存储后端盘符双记录（前端已去重）。后两项体验问题不替代关口项，前两项边界仍须明确告知。
- 阶段 3 还记录奖杯缓存/通知顺序写入的中断丢通知窗口、诊断未监听可能错过、网络只观察 IP 接口变化；本轮没有证据证明这些已解决，作为待设计侧复核的既有质量风险保留，不把推断写成实测故障。
- VRR/默认音频输出采用系统设置跳转、无法取得真实 FPS/温度/功耗时诚实未知，属于既定能力边界；待验的是这些边界是否在真实界面正确显示和可操作。

本轮只写本报告，不修改上述只读证据、业务源码或安装目录，不做 Git 提交。后续补验应在报告中补充执行环境、动作、观察和证据；在 G01–G13 对应需求项完成前，不签发 S1–S10 完整关口通过。

## 架构审核结论

审核日期：2026-11-28。仅阅读本报告、工作树内 `.spec/architecture.md` 与主工作区 `docs/console.md`；未检查源码、未独立核验链接证据、未运行命令或测试。本节判断文档一致性与验收闭环，不将报告转述的实测视作本审核另行复现。

**结论：报告对证据效力的划分审核通过；完整架构关口暂不通过。** 当前自动化、历史适配器/开发宿主实测与当前 Release 联调分开记录，9 项忽略未计通过，进程/模块加载未冒充渲染，S1–S10 未完成的判定诚实且与长期文档一致。以下问题须保留并闭环，不能从“自动化通过”推导架构整体实现或安全边界全部通过。

1. **分层说明自相矛盾（文档问题，未证明源码越层）。** 问题：概要设计明确 `shell-core` 零 Win32 依赖，却在其 `storage_io` 职责中直接写入 `ReplaceFileW`；本报告提到历史存储端口修复，但未说明最终调用归属。影响：无法仅凭三份文档确认原子替换由谁实现，以及领域层与原生适配器层是否保持单向依赖。建议：后续以实际端口实现补齐说明，将领域事务/错误语义与 Windows 文件替换执行分开，明确 `AppCoordinator` 唯一写入编排所有权；本审核不据此认定实现缺陷。

2. **安全边界缺逐项证据映射（全量签发前必补）。** 问题：报告已有 IPC/ACL、媒体删除及会话归属测试摘要，但未明确覆盖概要设计要求的窗口能力隔离、后端对象/session 校验与确认冷却、媒体来源/路径穿越/重解析点拒绝，以及 2 MiB Range/416/最多 4 路并发限制。影响：测试总数与正常媒体播放不能证明越权拒绝或大视频资源有界。建议：将现有自动化证据按这些边界逐项映射；缺证据项列待补，不必把可自动验证的拒绝路径全部转为手工。G04/G09/G11 继续覆盖真实强杀归属、运行中禁卸载和删除后引用失效。

3. **双窗口生命周期验收粒度不足（全量签发前必补）。** 问题：G05 正确保留真实游戏前台、双窗口挂起及资源指标，但尚未显式列出 `NavigationCompleted` 前置、迟到回调 epoch 失效、挂起失败可见诊断，以及恢复/rev 断层后的快照补齐；G05/G10 也未明确验证可见 Perf/Toast 的 LOW 策略与隐藏挂起互斥、Toast 消失后 overlay 重新挂起及后台扫描/素材轮询停止。影响：单次挂起成功和 CPU 达标不能证明快速切换无竞态、输入无残留或双窗口状态不分裂。建议：在 G03/G05/G10 下补充快速往返、按住输入切换、Toast/性能层开关、恢复时状态变化的观测；用相应自动化覆盖回调失败与代次路径，并保留真实 Release 的状态及资源证据。

4. **已知遗留尚未形成处置闭环（阻断全量通过，不等于本次发现实测故障）。** 问题：外部 `PBT_APMSUSPEND` 睡前准备“未接线”、奖杯缓存/通知顺序落盘的丢通知窗口、诊断可能漏接与网络可达性边界已诚实披露，但仅列待设计侧复核；G07/G08/G12 的手动场景不能自动消除这些实现或语义缺口。影响：异常恢复、后续解锁通知与可见错误仍无完整保证。建议：为每项给出明确的修复及复验，或经设计侧裁定的能力限制与对应用户说明，再据此关项；缺 Runtime 提示也应取得缺依赖条件下的实际证据。未接线项不能只靠补跑正常睡眠场景判通过。

5. **标准用户边界总体一致，NVML 能力仍有设计差异。** 问题：VRR/默认音频输出跳系统设置、HDR 按设备探测、反作弊拒绝与真实 FPS 不可用的处理均符合概要设计；但概要设计计划通过 NVML 读取温度/功耗，报告称“按现有裁定未知”，在本次三份文档中没有对应裁定依据。影响：无法区分设备/驱动不可用与计划能力尚未实现。建议：补充裁定依据或实现状态，按真实条件返回不可用原因；G07/G10 验证标准用户写入失败不破坏原值、恢复待办直接可见，不将 P4 只读/特权查询当作写入闭环通过。

6. **长期运行说明需同步输入与数据边界（非本报告真实性阻断项）。** 问题：`docs/console.md` 建议 Guide 竞争时用 Q，但概要设计限定 Q 仅在外壳前台且非文本输入时有效；游戏前台实际需全局 `Ctrl+Alt+P`/`Ctrl+Alt+Home`。该文档也只列领域数据目录，未提本报告观察到的独立 WebView2 用户数据目录。影响：用户在游戏前台可能无法按说明呼出控制中心，测试隔离/备份范围也易被误解。建议：后续同步 Q 与全局热键适用条件及冲突提示，注明领域数据和 WebView2 缓存的不同位置；本报告已明确隔离限制，不能扩写为旧数据完全未变或浏览器缓存完全隔离。

以上建议不改变本报告的“暂不签发全量通过”结论。本节只追加审核意见；未修改概要设计、长期文档、业务代码或安装产物，也未执行 Git 提交。
