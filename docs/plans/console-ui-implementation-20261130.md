# Console 已认可设计实施

## 授权与目标

2026-11-30，用户认可 Opus 5.5 组件精修稿，并要求实施产品界面修改。本计划取代此前设计阶段“不得修改产品 UI”的范围限制；不执行部署、推送或操作真实电源/游戏/显示设置。

在现有 React/Tauri 产品中完整实现已认可视觉与主路径，复用现有组件、数据与状态管理。不把 HTML 原型嵌入产品，也不把演示数据、假计时器和模拟提示当成真实功能。

## 依据与所有权

- 主工程基线 `4b95659`；主树 `.worktree/`、`design/icons/` 是其他工作的文件，不触碰。
- 设计工作树只读依据：`<project>/.worktree/console-review-design-20261130/docs/design/opus55/components/console-opus55-components.html`、同目录 `src/`、`review-notes.md` 以及上级 `console-annotated-comparison.html`、`comparison-notes.md`。
- 既有后端修复提交 `96603d183f20367730376316d56e7bdc37c14922`（分支 `t3/console-backend-recovery`）：直接复用 cherry-pick 纳入本隔离分支，接入 `system_recovery_get` / `system_recovery_retry` 与 `game_config_get` 故障保护，不重写后端恢复逻辑。
- 本工作区范围：`console/ui/` 完整实施、既有后端修复接入及本计划进度记录。

## 模块方案与关键决定

1. **后端恢复与 Bridge 契约（`console/ui/src/lib/bridge.ts`）**
   - 接入 `system_recovery_get` 与 `system_recovery_retry` 及 `RecoveryView` / `RecoveryField` / `OverrideValue` DTO；在 `api.gameConfigGet`、`gameConfigSave`、`displayApply`、`audioSetOutput`、`notesGet`、`notesSave` 等支持 `InvokeOptions.silent`，让界面能够在明确展示行内/保存栏错误的同时避免重复噪音 toast。
   - **显示预览/确认/超时协议边界**：后端尚未实现 `display_preview(req) -> { id, deadline }` / `display_confirm(id)` / `display_cancel(id)` 与后端超时安全回退，UI 不伪造前端 15 秒自动恢复倒计时，按真实 `display_apply` 能力提供即时应用、应用中与失败重试状态，并在交付说明中列出后端协议依赖。

2. **导航栈与上下文保真（`App.tsx`、`lib/libraryState.ts`、`lib/launchArgs.ts`）**
   - `App.tsx` 导航历史记录完整 `{ screen, opts }`，新增独立路由 `game_detail`；清理空壳 `Media` 顶栏入口（保留所有有效功能路由）。
   - `lib/libraryState.ts` 持久化游戏库当前标签、平台/类型/收藏筛选、排序、搜索词、合集展开状态、焦点索引与滚动偏移，确保「游戏库（含第 20 款与末排）→ 游戏详情 → 子页 → 返回」完整恢复上下文。
   - `lib/launchArgs.ts` 实现带引号参数解析与序列化（`parseLaunchArgs` / `formatLaunchArgs`），保留 `string[]` 数组边界与含空格参数，绝不用 `.split(/\s+/)` 破坏路径边界。

3. **统一组件语言与无障碍（`styles.css`、`Glyph.tsx`、`Dialog.tsx`、`Options.tsx`、`SettingRow.tsx`、`RunningChip.tsx`、`NotesSheet.tsx`、`TrophyCard.tsx`）**
   - 主操作白底常驻，焦点改用独立外环（深色间隙 + 亮色外环；高对比模式为黑隙 + `#ffd84d` 黄环）。
   - 次按钮增加深色底衬、底部 `HintBar` 增加半透明深色衬底，在亮背景、高对比和大/特大字号下均可辨认；`.reduced` 保持有效。
   - 复用产品 `TrophyIcon`、`PlatformIcon`、`Glyph` 与真实后端奖杯等级映射（≤5% 金、≤20% 银、其余铜，白金为全达成独立派生）。
   - `SettingRow` 覆盖 5 种控件类型（`edit` / `ro` / `ext` / `dis` / `nav`）与 3 种运行态（`saving` / `failed` / `changed`），修复只读项白底聚焦值消失问题。
   - `RunningChip` 在查看非运行页面或查看游戏 A 而后台运行游戏 B 时持续显示于顶栏；`NotesSheet` 位于顶栏下方且始终绑定查看对象 A，绝不遮挡后台运行提示 B。

4. **核心页面落地**
   - **首页（`Home.tsx`、`TopBar.tsx`）**：Opus 5.5 布局（左上横排封面含游戏库/奖杯柜、右上系统图标与通知/恢复弹层、左下 Logo/元数据/主次按钮含游戏配置与笔记、右下笔记与游玩时间/奖杯卡），保留预告片、壁纸轮播、BGM、公告、DLC、网络面板、收藏/隐藏与电源入口。
   - **游戏库（`Library.tsx`）**：独立网格视区（位于标签栏与底部提示之间，上下渐隐 + 右侧滚动条），末排聚焦完整滚入视区、长标题两行截断、末列右对齐；保留全部/已安装/收藏/合集/已隐藏标签、平台图标下拉菜单、拼音搜索、添加本地游戏与封面比例切换。
   - **游戏详情（`GameDetail.tsx`）**：独立页面，明确区分查看对象 A 与后台运行 B（主动作、笔记、配置、更多菜单均绑定 A），底部四卡（关于、五态奖杯卡、笔记预览、配置摘要），支持公告/DLC/沉浸档案/壁纸截图入口。
   - **奖杯（`Trophies.tsx`）**：复用真实 `TrophySetView` 与等级映射，对齐 Opus 5.5 头部总进度、四级统计、筛选/排序/布局切换、独立滚动视区与右侧稀有度详情卡。
   - **按游戏配置（`GameConfig.tsx`）**：读取失败进入保护页且禁止保存、不覆盖真实配置；显示器不可用时仍保留已存显示配置并允许编辑无关项；启动参数保留数组边界与分词预览；底部保存栏覆盖未保存/保存中/保存失败（不丢编辑）/已保存；未保存离开弹出明确三选一确认（保存并离开 / 放弃更改并离开 / 继续编辑）。
   - **设置（`Settings.tsx`）**：统一使用 `SettingRow`（含应用中和应用失败行内反馈、只读锁、外链箭头、禁用原因说明），完整保留账号绑定/同步、媒体插件、网络/代理、显示与音频、手柄、通知与夜间、主题与首页、无障碍、系统恢复重试与版本信息。
   - **首次设置（`Setup.tsx`）**：Opus 5.5 顶部步骤条 + 左文右图宽敞电视布局，包含手柄 1P–4P 与震动测试、电视四角安全区标记与显示信息、声音与网络、平台登录/扫描与扇形封面展示，全部调用真实 IPC。
   - **弹层与恢复（`Dialog.tsx`、`GameView.tsx`、`Notifications.tsx`、`Downloads.tsx`、`Toasts.tsx`）**：居中毛玻璃弹窗与 2 秒危险操作延时（切换游戏双封面确认、卸载确认）、启动失败弹窗、通知中心与首页通知弹层接入真实 `system_recovery_get/retry`、下载页按真实能力提供平台管理入口、手柄断开非遮挡提示。

## 进度

- [x] 读取设计稿、对比/验收笔记、既有后端修复提交与现有 UI 调用链。
- [x] 纳入既有后端修复提交 `96603d18`（本分支 `994330d`）并扩展 `bridge.ts` 恢复契约。
- [x] 实现统一组件语言、焦点/按钮/行状态、笔记抽屉、奖杯卡与导航上下文，并完成失败错误可见性审计（`b80d5a0`）。
- [x] 完成首页、游戏库、独立详情、奖杯、按游戏配置、设置、首次设置与通知/下载/弹层，并修复像素验收中发现的两处真实布局缺陷（游戏库列标题宽度溢出 `3d2c4b2`、首页顶栏横排磁贴与右上 `TopBar` 重叠 `4c295dc`）。
- [x] 执行 UI build（`tsc --noEmit && vite build`）、22 项真实 DOM 交互断言（`artifacts/ui-verify/verify-real-ui.mjs` 22/22 通过）、Rust 范围测试（`fmt --check`、`capabilities` 4/4、`recovery` 3/3、`commands::session::tests` 11/11、`unavailable_display_keeps_saved_config_and_allows_unrelated_edits` 1/1、`shell-core` 84/84）与 `html_preview` / 1920×1080 真实 React 渲染验收。
- [x] 整理本地提交与交付报告。

## 主控独立验收与补修（2026-11-30）

子代理交付后独立检查调用链并补修以下实际问题：

- `NotesSheet.tsx` 的读取 effect 依赖父组件内联回调，首页读取后更新缓存会再次读取。改为回调引用，读取只依赖游戏 ID；卸载忽略过期读取，编辑/写入期间不让失效通知覆盖内容。
- 笔记读取期间原来允许手柄新建，保存期间可继续删除/编辑，失败后直接关闭会丢掉待重试内容。增加同步 I/O 保护、失败内容可见、关闭前明确保留/重试/放弃选择。
- `launchArgs.ts` 原实现将带空格且以反斜杠结尾的路径与后续参数合并。修改不相关配置也会触发重新解析，因此采用成对的 Windows 引号/反斜杠规则；回归测试在修复前失败、修复后通过。
- `GameConfig.tsx` 保存等待期间仍能修改 draft，响应回来会覆盖这些新编辑。保存期间阻止再次修改、重复保存和放弃/离开。
- 原 DOM 检查用不存在的 `.val` 检查 HDR 值颜色，空字符串也会通过。修正为 `.ms-row-val` 并要求实际取到颜色；实测为 `rgba(10, 12, 17, 0.78)`。

验证结果：前端 TypeScript/Vite 构建通过；启动参数回归 2/2；真实编译 React + 隔离 IPC 的 DOM 检查 29/29，0 未捕获异常。新增慢读、慢写、失败重试、关闭保护、重复请求与配置保存并发场景。Rust 未改动，沿用本计划上一轮范围测试结果，不将前端 fixture 验证称为硬件联调。

复现（Node 24，Windows Edge）：

```powershell
# 在 console/ui 内
& 'C:\Program Files\nodejs\corepack.cmd' pnpm run build
node --test tests/launchArgs.test.mjs
node tests/build-preview.mjs '<project>/.worktree/console-review-design-20261130/docs/design/opus55/components/src/assets.json'
node tests/verify-real-ui.mjs
```

验证源文件保留在 `console/ui/tests/`；图片包使用已认可设计的 `assets.json`，构建预览时必须明确传入。日志、截图和预览生成于 gitignored `artifacts/ui-verify/`。预览带有示例数据，IPC 为隔离测试实现，不能用于判断真实硬件功能可用。

实际前端预览：`http://<lan-host>:18755/console-ui-implementation.html`（本机 HEAD 200）。既有设计入口保持可访问。尚未完成完整 Tauri/WebView2、物理手柄、真实游戏和显示模式联调；显示 15 秒回退依然依赖未实现的后端协议。Vite 保留大包提示（JS 约 1.44 MB / gzip 444 KB），未据此声称存在已测得的启动卡顿。

集成检查：主线仍为 `4b95659`，主树存在他人未跟踪 `.worktree/`、`design/icons/`；依工作约定保持隔离分支，不清理他人文件，不合并。

## 合并与 Windows Release 编译（2026-11-30）

用户明确要求合并并编译。已确认主线已跟踪文件干净、实施分支干净、无分叉或冲突；主线从 `4b95659` 快进到 `4116833`。未跟踪的 `.worktree/`、`design/icons/` 与合并路径不重叠，保持原样，不隐藏、不删除、不提交。

执行项目 `scripts/build-console.ps1 -OutputRoot <project>\artifacts\console-ui-20261130`。主树原有 `node_modules` 存在无法打开的 framer-motion 依赖，完整移动保留到 `artifacts/console-build-20261130/node_modules-before-merge`，按原锁文件重新安装成功，未修改依赖版本。

- UI TypeScript/Vite 构建通过；主线启动参数回归 2/2。
- Tauri x64 Release 和 NSIS 安装包生成成功；Rust fmt 与 clippy 通过。链接器仍报告既有 LNK4098 CRT 库警告。
- 构建脚本在测试门槛处停止，因此未执行脚本的整包发布。已将成功生成的安装包单独复制至 `artifacts/console-ui-20261130/installer/Modular Shell Console_0.1.0_x64-setup.exe`，大小 29,862,326 字节；SHA-256 `B6EB4A840FF20741ADF3F569F18D64A6FA46375D065B821E1EB8721B237EC926`。这是编译产物，不标记为全测试通过的发行包。
- 完整 `cargo test --locked --workspace --target x86_64-pc-windows-msvc --no-fail-fast`：359 通过、10 失败、14 ignored、1 filtered。日志 `artifacts/console-build-20261130/workspace-tests.log`。
- 7 项是此前的 DPAPI/凭据问题；其余 3 项为 `capture::tests::declared_protected_window_is_rejected`（SetWindowDisplayAffinity 返回 0x80070008）、`window::tests::native_window_switches_overlay_styles`（DWM flush 0x80263001）、`session::tests::multiple_real_top_level_windows_are_not_guessed`（窗口选择返回 None）。分别串行重试仍失败，不能归因为测试并行；对应生产文件不在本次修改范围，仍需有可用交互桌面的环境验证，不据此修改产品逻辑或跳过测试门槛。

未运行安装程序、未启动应用、未推送远端。Release 可执行文件保留在 `console/target/x86_64-pc-windows-msvc/release/ModularShell.Console.exe`；推荐使用包含运行时资源的 NSIS 安装包。

## 10 项失败的根因复核与构建前检查（2026-11-30）

用户要求解释失败并直接修复简单问题。未修改生产凭据加密、窗口判断或测试断言，也没有新增 ignore/skip。

1. 原执行器处于 Windows Session 0，`UserInteractive=False`，用户实际桌面为 Session 2。使用当前用户的交互式令牌、普通权限创建临时按需任务（隐藏 PowerShell），在 Session 2 运行原始完整测试；测试后移除临时任务。结果 **362 passed、7 failed、14 ignored、1 filtered**，之前 3 项原生窗口/DWM 失败全部通过。说明这 3 项是测试运行会话错误，无需改变产品逻辑。
2. 其余 7 项：账号登录提交/解绑 2 项，DPAPI 加解密/凭据库 2 项，插件凭据配置及相关运行时 3 项。同一 Session 2 内，独立 .NET `ProtectedData.Protect` 对内存合成样本也报 `Access is denied`。CryptSvc、KeyIso、VaultSvc 均在运行。已排除仅由 Rust 实现或 Session 0 导致的可能性；尚未确定 Windows 用户凭据环境拒绝访问的更底层原因，不能声称已修复这 7 项。未读取真实凭据或修改用户主密钥、账户权限。
3. 小修复：`scripts/build-console.ps1` 在依赖安装和编译前检查交互桌面及当前用户 DPAPI 合成数据往返；环境不满足时明确指出桌面会话/Windows 凭据环境问题，停止完整验证发布流程。无绕过开关，不用弱加密代替 DPAPI。
4. 验证：Session 0 启动构建在第一阶段明确拒绝；Session 2 启动构建明确报告 DPAPI 不可用，均没有创建产物目录。脚本语法及差异检查通过。只改构建前检查和文档，因此无需重复编译未变更的程序或重跑已完成的全套测试。

证据：`artifacts/console-build-20261130/desktop-validation/result.json`、`workspace-tests.log`、`build-preflight-result.json`、`build-preflight.log`。现有安装包未改动；当前用户环境中的账号/插件密钥保存仍需在 DPAPI 恢复后联调，不能把失败只当成无影响的测试噪声。

Windows API 依据：[CryptProtectData](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)、[DwmFlush](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/nf-dwmapi-dwmflush)。

## 免安装测试包交付（2026-11-30）

用户要求直接打开 EXE 测试。确认 `git diff 4116833 HEAD -- console` 无变化后，复用该源码已成功编译的 x64 Release，整理至 `artifacts/console-portable-20261130/ModularShell.Console.exe`，同时包含 SDL2、许可证、3 个插件清单、yt-dlp 和使用说明。没有改程序或用 HTML 演示替代原生程序。

复用项目打包校验函数，AMD64 PE、SDL2 必要导出、8 个文件的尺寸/SHA-256 与完整目录清单校验全部通过。EXE SHA-256：`85FA1CDD9D62ECFDD974BBF0197F75E66C140BE09CB2A31F2194795F41EFD3A4`。本机 WebView2 Runtime 已确认存在。未替用户启动应用，目录可直接双击测试；移动时必须保留 runtimes/plugins/tools。7 项 DPAPI 问题仍在使用说明和 manifest 中注明，本包不冒充已通过全部发行门槛。
