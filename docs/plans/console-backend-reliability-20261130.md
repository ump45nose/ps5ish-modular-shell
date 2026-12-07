# Console 后端可靠性修复（2026-11-30）

## 范围和决定
- 仅 console/crates、console/src-tauri 后端；不改 UI，不执行真实设备操作或发布构建。
- 配置读取独立于显示能力；仅用户改变显示配置时重新验证能力，不能用默认数据覆盖原配置。
- 恢复待办保留原始记录，外部变化不盲目恢复；外壳可进入，提供主窗口专用状态/重试接口，事务未完成不得覆盖。
- 文档备份加载生成去重、脱敏且持久化的系统通知。
- IPC 错误保持 code/retryable，使用中文领域信息，不传原始路径/凭据。
- 保留结算 intervals 的重试优先于 AlreadyRunning 判断。

## 验收
故障注入验证配置/备份/恢复/结算，执行 fmt、clippy、workspace tests；记录实测与未验证项。UI 状态展示、重试操作和显示预览确认均为联调依赖。

## 显示预览方案（未启用）
现有 display_apply 是一次性立即应用，没有确认租约和超时恢复，不宜直接改成自动回退。完整方案需：preview(request) 先持久化原始语义模式/HDR 与 transaction id，再应用并返回 id/deadline；confirm(id) 仅确认相同租约；cancel(id)/超时/进程恢复共用原有安全恢复逻辑，外部修改不得覆盖。预览期间禁止另一显示事务，UI 必须提供倒计时确认/取消与恢复失败入口；主线程计时不能依赖 UI 存活。先与父线程/UI 设计对齐后整体实现，本次不启用半条链路。

## 进度
- 后端修复、故障回归、fmt/clippy 与工作区验证已完成；未做 UI/真实设备联调。
- 已核对 `session_launch_game -> recover_game_overrides -> prepare_overrides`、Completed 结算、保留 completion 重试以及 ExitDesktop 维护退出；保留原有磁盘事务冲突检查与退出前恢复约束。


## 实现结果与边界
1. `game_config_get` 返回真实持久化配置，显示查询失败只影响 `unavailableReasons.display`。保存时，仅修改显示配置或从关闭转为启用 autoApply 才要求显示能力验证；修改启动参数、关闭自动应用或移除显示覆盖不受断连阻断。数据结构验证仍由核心保存逻辑执行。
2. 启动通过 `recover_startup_overrides` 放行设备断开、查询/应用失败、外部修改等恢复待办；每条未完成记录继续持久化。恢复记录写入失败仍传播错误，不伪装成功。手柄/性能恢复也先持久化成功再发布内存结果。进程内恢复、启动前检查与维护退出继续使用同一恢复逻辑。
3. 未请求新覆盖的游戏可在旧设备恢复待办存在时启动；请求新覆盖的游戏仍被拒绝。`prepare_overrides` 原有主记录/备份冲突检查保留，未完成事务不会被覆盖。游戏结束时，设备恢复待办不再阻止独立的时长结算，待办通过恢复接口单独呈现；真正的结算/持久化失败仍保留 completion。
4. `session_launch_game` 在 AlreadyRunning/RunningConflict 判断之前重试保留的 completion。使用完全相同的 intervals，写入成功后清除旧会话与 completion；失败仍保留二者。成功结算不删除未解决的显示恢复记录。
5. 四类文档（设置、资料库、通知、覆盖记录）的备份 source/diagnostics 转为固定中文系统通知。迁移预检只读地保留资料库备份来源；即使旧资料导入先修复主文件，仍会产生恢复通知。该来源只存在于 ImportPlan 内存，不新增持久化字段。按文档域合并重复通知并保持已读状态，先持久化再进入快照；通知不包含路径、凭据、原始诊断或事务标识。
6. IPC 保留既有 code/retryable，已知领域错误使用静态中文提示，未知错误按错误码提供安全中文操作建议；不转发任意 PortError 文本。保留 main/overlay ACL，新增恢复命令仅 main 可调用。

## 必需前端契约（尚未联调）
- 主窗口调用 `system_recovery_get()` 和 `system_recovery_retry()`，均返回 `Read<RecoveryView>`；retry 在工作线程持有现有 launch lease，运行中的游戏会阻止恢复。ACL、build manifest 与 invoke handler 已注册，overlay 不新增权限。
- `RecoveryView = { status: "clear" | "active_game" | "pending", pendingFields: [{ field, original }], nextStep: string | null }`。
- `field` 为 `display_mode | hdr | controller | perf_level`。`original` 沿用现有核心值的带标签序列化，例如 HDR：`{ type: "hdr", value: { display_key: "稳定显示标识", enabled: false } }`；显示模式 value 含 `display_key` 和 `mode`（width/height/refreshNumerator/refreshDenominator）。这里的标识是已有显示稳定身份，不能当作文件路径或 UI 名称使用。DTO 不发送记录文件路径、底层日志、game/session/transaction id。
- `clear` 表示无待办；`active_game` 表示记录存在且当前有跟踪会话，需先结束游戏，不应提供可执行的恢复按钮；`pending` 展示字段的原值、nextStep 和“重试恢复”。retry 返回 pending 表示仍未完成，不能显示成功。持久化等错误返回标准 IpcError，不应只依据 HTTP/调用完成就提示成功。
- 在启动快照后、会话变化后、相关操作失败后刷新恢复状态，并采用 retry 的返回值；无需持续轮询。状态和错误必须在 UI 直接可见。外部修改或设备不可用时，提示接回设备或按记录原值在系统设置恢复后重试；后端不提供盲目覆盖/丢弃记录的操作。
- GameConfig 必须保留返回的真实 config，并展示 unavailableReasons；不能将能力失败转换为默认配置后保存。GameView 原重试入口仍调用 session_launch_game；后端会先结算已退出会话，再尝试启动，不应自行把失败会话解释为可聚焦进程。
- **未完成依赖**：恢复状态/通知入口展示、原始显示值说明、重试按钮、错误可见性及 GameConfig/GameView 实际联调交由父线程与设计协同。本次只验证后端契约，不能宣称完整用户链路完成。

## 显示预览接口补充分析（仅设计）
- 游戏 ActiveOverrides 带 game/session 身份，不应为独立显示预览伪造游戏身份。预览记录应只保存事务 id、原值和预期值；进程内维护确认期限与单调计时器，进程重启直接走安全恢复，不恢复确认窗口。
- preview 返回事务 id/确认截止时间，confirm/cancel 校验相同事务；确认前重查当前值，超时/取消/重启均复用“当前=预期才回滚、当前=原值才清除、否则保留待办”的比较规则。记录创建必须在系统写入之前，记录删除必须在确认或验证恢复之后。
- 与游戏覆盖及其他显示设置共享 launch lease 和显示事务冲突检查；待恢复记录会阻止同设备同字段的新写入。后台超时不能依赖前端页面或事件回调存活。
- UI 必须实现可见倒计时、确认、取消及恢复失败处理后才能启用。当前 display_apply 调用与行为未改；上述新协议/记录尚未实现。

## 验证记录
环境：Windows 原生 PowerShell；基线 main `4b95659`；隔离分支 `t3/console-backend-recovery`。Rust cargo 位于 `$env:USERPROFILE/.cargo/bin/cargo.exe`，目标 `x86_64-pc-windows-msvc`。

准备（仅隔离目录的构建资源，不发布）：
```powershell
& scripts/restore-sdl2.ps1 -OutputRoot (Join-Path (Get-Location) 'console/target/bundle-resources')
New-Item -ItemType Directory -Force console/target/validation-ui
Set-Content console/target/validation-ui/index.html '<!doctype html><title>Backend verification only</title>'
$env:TAURI_CONFIG = '{"build":{"frontendDist":"../target/validation-ui"}}'
```
首次测试确实因缺 SDL 资源、其后缺 frontendDist 中断。按项目锁定 SHA 的 SDL 恢复脚本准备资源；TAURI_CONFIG 仅为后端验证指向 target 中的占位资源，不修改 console/ui，不代表真实前端构建或联调通过。

命令（下列 cargo 指完整 cargo.exe 路径）：
```powershell
cargo fmt --all --manifest-path console/Cargo.toml -- --check
cargo clippy --locked --workspace --all-targets --manifest-path console/Cargo.toml --target x86_64-pc-windows-msvc
cargo test --locked --workspace --no-fail-fast --manifest-path console/Cargo.toml --target x86_64-pc-windows-msvc
cargo test --locked --manifest-path console/Cargo.toml -p modular-shell-console --test recovery --test capabilities --target x86_64-pc-windows-msvc
cargo test --locked --manifest-path console/Cargo.toml -p modular-shell-console --lib commands::session::tests --target x86_64-pc-windows-msvc
cargo test --locked --manifest-path console/Cargo.toml -p modular-shell-console --lib commands::system::tests::unavailable_display_keeps_saved_config_and_allows_unrelated_edits --target x86_64-pc-windows-msvc
git -c core.whitespace=cr-at-eol diff --check
```
- fmt、最终 clippy、diff 检查通过。测试链接出现 LNK4098 CRT 库警告，测试程序可执行；clippy 最终无告警。
- 故障回归实测：显示器断连、查询失败、外部模式变更均保留原始记录且不写设备；安全重试后清除记录；磁盘记录占用时启动恢复仍报 FileBusy；新事务不能覆盖旧事务。测试 system 为假实现，未操作真实显示。
- 四类备份加载（含迁移先修复主文件）、中文通知去重/持久化/脱敏、配置读保真/无关编辑/启用意图验证、结算失败保留完整 intervals/成功后退出旧会话/不重复计时/保留覆盖记录均通过。恢复+ACL 7 项通过；session 11 项通过；配置故障回归通过。
- 未排除任何测试的完整工作区执行：**362 通过、7 失败、14 ignored**。失败为以下现有凭据测试，6 项直接报告 `AccessDenied: Unable to process encrypted credentials`，另 1 项失败在同一 vault 保存步骤。实测表明当前运行环境的 DPAPI 操作不可用；未读取真实用户凭据，未修改凭据实现，也不将这些测试记作通过。
- 为覆盖剩余工作区，随后以相同命令并追加以下精确 `--skip` 重跑：**362 通过、0 失败、14 ignored**；跳过的 7 项仍未验证通过。完整与过滤后的日志分别为隔离目录 `console/target/backend-workspace-tests.log`、`console/target/backend-workspace-without-dpapi.log`，clippy 日志为 `console/target/backend-clippy.log`（这些生成日志不提交）。

精确跳过列表（传给测试 harness，即 cargo 命令的 `--` 之后）：
```text
--skip commands::accounts::platform_account_tests::login_commit_rejects_closed_window_even_if_generation_unchanged
--skip commands::accounts::platform_account_tests::disconnect_revokes_only_its_dpapi_secret_and_blocks_old_writes
--skip dpapi::tests::dpapi_round_trip
--skip dpapi::tests::vault_persists_and_removes
--skip plugins::runtime_tests::configuration_preserves_sets_and_removes_encrypted_key
--skip plugins::runtime_tests::list_and_enable_do_not_wait_for_media_network_work
--skip plugins::runtime_tests::official_and_plugins_skip_when_media_already_exists
```
未执行发布 build-console.ps1、未启动真实游戏、未修改真实显示/音量/电源；现有原生测试仅在临时目录启动测试用睡眠进程。真实设备与完整 UI 联调未验证，显示预览协议未实现。保留单一本地提交检查点，不 push、不创建 PR、不合并。
