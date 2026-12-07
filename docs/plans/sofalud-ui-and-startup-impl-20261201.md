# SOFALUD 正式产品 UI 落地与自定义启动体验实施记录

## 范围与基准

- 工作分支：`t3/polish-sofalud-ui-startup`（基于 `fe00824`，已含 SOFALUD 品牌集成 `50060aa` / `6ce3ebe`）。
- 视觉基准（只读）：`<project>/.worktree/design-original-polish-20261201/design`（提交 `a04f483`，含 `48e5e4e` / `ea6f639` / `e1842f3`），交互预览 `artifacts/design-polish/modified.html`，决策记录 `docs/plans/design-original-polish-20261201.md`。
- 不修改参考设计目录、源图标、主工作区及其他 worktree；不修改 `docs/plans/sofalud-design-and-startup-20261201.md`；不 push/部署/合并主线。

## 关键设计与数据诚实决策

### 目标 1：原版 PS5 认可精修落地真实产品
1. **首页与详情合流（`Home.tsx`、`HomeInfo.tsx`、`HomeHub.tsx`、`NoteStrip.tsx`、`TopBar.tsx`）**
   - 恢复原版 PS5 横排封面 rail（`ANCHOR=96, TOP=124, SMALL=116, BIG=174, GAP=18`）、全宽 `TopBar`（左侧「游戏」标识，不恢复无后端的空壳「影视」页；右侧保留网络/搜索/下载/通知与恢复角标/手柄/设置/头像/电源/时钟）。
   - `HomeInfo`：当前播放胶囊移除类别前缀；主按钮行改为「开始游戏 / 安装（或运行中时返回/关闭）」+ 仅图标 `68×68` 的「游戏配置」「笔记」按钮（聚焦/悬停显示标签胶囊）；游玩时间融入元信息行；右侧恢复原版简介与紧凑奖杯摘要卡。
   - `NoteStrip`：位于元信息行下方（`left-[96px] top-[908px]`），无底色卡片，按行每 6.5 秒交叉淡入轮播，悬停/聚焦暂停，空笔记不占位；减少动效时静态切换。
   - `HomeHub`：移除重复的 `config` 与 `notes` 大卡；保留奖杯、预告、新闻、DLC、画面集、音乐、游玩记录、游戏素材 8 卡，后排统一材质与底部标题。
     - **DLC 卡**：接真实 `games_get_dlc` 与 `dlc:images-ready`，保留大数字总数、最近发布 3 项真实官方图与名称（按 `releaseDate` 降序，不伪造未提供字段，非 Steam/未加载/失败诚实提示）；点击打开 `DlcSheet`。
     - **音乐卡**：黑胶唱片 `[data-record]` 藏于封面后持续挂载，播放旋转、暂停保持角度、减少动效静止；接真实 `bgm` 控制器。
     - **游玩记录卡**：展示真实总时长与 `archive.months` 12 月柱图；后端暂未记录会话次数，字幕诚实展示 `记录始于 … · 过去 12 个月` 或 `过去 12 个月`，不伪造次数。
   - 从游戏库打开游戏时跳入 `Home` 并以 `previewGame` 方式置入横排但不篡改最近游玩排序，`HintBar` 显示 `○ 返回游戏库`，返回时完整恢复游戏库状态。移除未在后端注册的 Opus 5.5 孤立 `GameDetail` 路由。
2. **全屏双栏笔记编辑器（`NotesSheet.tsx`）**
   - 按认可稿改为全屏双栏（游戏背景模糊 + 左封面/游玩时长 + 右全高纯文本编辑区 + 底部 `✕ 屏幕键盘` / `△ 保存`）。
   - 严格绑定当前查看游戏 A，若后台正运行游戏 B 则在左栏明确标注 `后台运行：{B} / 当前记录属于 {A}`。
   - 完整保留 `4116833` 的异步读写安全：`loadGeneration` 防乱序、`ioBusy` 防并发、读取失败保护禁写并可重试、保存失败留稿与重试、未保存离开三选一确认、保存中禁止关闭。
3. **游戏库（`Library.tsx`、`lib/libraryState.ts`、`Dialog.tsx`）**
   - 顶部标签 `["你的游戏", "已安装", "收藏", "合集"]`（已隐藏游戏保留在「合集 → 已隐藏」中），连续滑动下划线 `layoutId="lib-tab"` + 带方向切换动画。
   - 平台、类型、排序工具均使用当前值对应图标且无常驻文字（排序按钮附带升/降序小箭头）；菜单均展示对应图标、名称与选中标记，排序菜单带分隔线及升/降序语义提示（`旧 → 新`/`新 → 旧`、`A → Z`/`Z → A`、`低 → 高`/`高 → 低`）。
   - **排序数据诚实性**：`Catalog`/`GameView` 当前没有入库时间 `addedAt` 字段，因此只提供由真实后端字段支撑的 4 种双向排序：`最近游玩`（`lastPlayedAt`）、`名称`（`title`）、`游玩时长`（`playtimeSeconds`）、`奖杯进度`（`trophyProgress`），不伪造「最近添加」排序。
   - 封面焦点使用轻单环（`layoutId="lib-game-focus"`，`2px` 边框）+ 轻抬升（`scale 1.008, y -3`），排序/比例切换保留 `layout` 动画且不因焦点移动触发多余重排；完整保存/恢复筛选、排序字段与方向、搜索、合集、焦点与滚动（含末排完整滚入）。
4. **设置与可靠性保留（`Settings.tsx`、`GameConfig.tsx`、`RecoveryCard.tsx`）**
   - 设置分类栏改为纯文字列表 + 滑动高亮（对齐认可稿），保留右侧实时预览（含主题预设、启动画面预览等）、`SettingRow` 读写/禁用/外链/保存中/保存失败行内状态与系统恢复卡片。
   - 保留 `GameConfig` 全部配置保真、显示不可用保护、`launchArgs` 引号解析与保存并发保护。

### 目标 2：自定义启动视频 / 图片与丝滑进主页体验
1. **后端配置与受控媒体接口（`shell-core/src/settings.rs`、`media_proto.rs`、`commands/settings.rs`、`dto.rs`、`lib.rs`）**
   - `StoredSettings` 新增 `#[serde(default)] pub boot_media: BootMediaConfig`（`mode: "builtin" | "video" | "image"`，`file: Option<String>`，`mime: Option<String>`，`name: Option<String>`）；旧 `settings.json` 缺省无痛兼容内置方案。
   - `media_proto.rs` 的 `AssetKind::Video` 允许 `video/mp4` 与 `video/webm`（WebView2/Chromium 原生可解码），复用 Range `206` 分片与受控 `ms-media` 句柄；图片复用 `image/png`、`image/jpeg`、`image/webp`。
   - 明确格式与体积上限并做魔数校验：视频 MP4/WebM ≤ 100 MB；图片 PNG/JPG/WebP ≤ 24 MB。
   - 新增 `main` 窗口专属命令：
     - `boot_media_import(kind: "video" | "image") -> Read<Option<BootMediaView>>`：打开原生文件选择器 → 校验扩展名/大小/魔数 → 原子写入 `<data_root>/boot-media/` → `commit_with_media` 注册句柄并持久化 `settings.json` → 成功后清理旧托管文件；任何校验/读取/写入失败均清理临时文件并保持上次有效配置。
     - `boot_media_reset() -> Commit`：恢复内置启动画面，持久化后撤销旧句柄并清理托管文件。
   - `settings_update` 支持切换 `bootMode`（仅当已导入对应类型素材时允许切到 `video`/`image`）。
   - 启动时 `lib.rs` 注册已配置的 `boot_media` 文件为 `ms-media` 句柄；若文件缺失/不可读则标记 `bootMediaMissing = true`（不阻断启动），前端自动回退内置流程并给出简短提示。
2. **无缝启动与进主页衔接（`bridge.ts`、`App.tsx`、`Boot.tsx`）**
   - `bridge.ts` 暴露初始化状态 `bridgeState: "loading" | "ready" | "error"`、`bridgeError` 与 `retryBridgeInit()`。
   - `Boot` 启动即挂载为顶层浮层，避免冷启动白/黑屏加载页；初始化失败直接显示错误与「重试初始化」按钮。
   - `bridgeState === "ready"` 后主页（或首次 `Setup`）在 `Boot` 下方静默预挂载（`bootActive` 期间屏蔽主页输入与 BGM/预告自动播），待启动动画/视频结束或用户跳过后，通过连续淡出 + 背景柔和揭示进入主页/向导，无黑帧、无假进度百分比、无强迫等待。
   - 内置启动使用 SOFALUD 品牌标识、冷色光晕、克制粒子（尊重 `particles` 与 `reduced`）及 `lib/sound.ts` 合成启动声；视频播放期间不叠加启动声与 BGM；尊重音量/静音/夜间模式/减少动效；处理自动播放声音受限（静音续播并提示开启声音/跳过）；跳过事件同步消费不穿透主页；完成回调 `doneRef` 单次触发；卸载时完整清理 timer、`<video>` 源与监听。
   - 设置中「启动画面」支持选择模式、导入本地视频/图片、实时预览与恢复默认，并展示格式与体积限制。

## 验收标准与进度

- [x] 阅读计划、项目约定、认可原型源码与截图、既有后端与前端调用链。
- [x] 完成 Rust 启动媒体配置、校验、托管复制、ms-media 注册及单元测试。
- [x] 完成 Home / HomeInfo / HomeHub / NoteStrip / NotesSheet / TopBar 认可设计落地。
- [x] 完成 Library / Dialog Menu / Settings 认可设计落地与自定义启动设置。
- [x] 完成 Boot 无缝启动体验、初始化失败重试、跳过隔离与生命周期清理。
- [x] 执行 Rust fmt / clippy / 关键测试、Console UI TypeScript + Vite 构建、前端单测与 Headless Edge 全场景 DOM + 截图验收。
- [x] 按可验证检查点提交并汇总报告。

## 验证记录与已修复缺陷

### 实施与验收过程中发现并修复的关键问题
1. **`App.tsx` 全局快捷键在 Boot 结束后吞没子页面输入**：`MainWindowShell` 与 `Home` 的 `useActions` 同时随 `bootVisible` 变为 `false` 启用时，父组件 effect 晚于子组件入栈，且全局 `useActions` 未对未处理动作 `return false`，导致冷启动结束后键盘/手柄方向键无法到达 `Home`。已在 `App.tsx` 为非 `quick`/`power` 动作显式 `return false` 并通过真实编译 DOM 导航验证。
2. **`Settings.tsx` `homeCount` 选项与后端校验不一致**：原 UI 提供 `8` 款，与 `shell-core/src/settings.rs` 合法值 `[5, 9, 12, 16]` 冲突；已统一为 `[5, 9, 12, 16]`。
3. **`Setup.tsx` 首屏品牌文案残留**：首次设置步骤 1 仍显示「欢迎使用 Modular Shell」，已统一为「欢迎使用 SOFALUD」。

### 实测命令与结果
- **Rust 格式化 / 静态检查 / 单元测试**（因 C 盘剩余空间受限，编译目标目录使用 `CARGO_TARGET_DIR='<build-dir>'`，`TAURI_CONFIG='{"build":{"frontendDist":"../target/validation-ui"}}'`）：
  - `cargo fmt --all --manifest-path console/Cargo.toml -- --check`：通过（exit 0）。
  - `cargo clippy --locked --workspace --all-targets --manifest-path console/Cargo.toml --target x86_64-pc-windows-msvc -- -D warnings`：通过（exit 0）。
  - `cargo test --locked --manifest-path console/Cargo.toml -p shell-core`：全部通过（含 `boot_media` 旧配置兼容、魔数校验、体积上限与合法模式测试）。
  - `cargo test --locked --manifest-path console/Cargo.toml -p modular-shell-console --lib commands::settings::tests`：8/8 通过（含 `boot_media_import_persists_across_source_removal_and_handles_failures` 验证源文件移除后持久可读、异常文件拒绝保留旧配置及重置清理）。
  - `cargo test --locked --manifest-path console/Cargo.toml -p modular-shell-console --lib media_proto::tests`：2/2 通过（含 `video/webm` 与 Range/协议策略校验）。
  - `cargo test --locked --manifest-path console/Cargo.toml -p modular-shell-console --test capabilities`：4/4 通过（验证 `boot_media_import` / `boot_media_reset` 仅 `main` 窗口授权，不泄漏到 overlay）。
  - `cargo test --locked --manifest-path console/Cargo.toml -p modular-shell-console --test recovery`：3/3 通过。
- **Console UI 构建与单元测试**：
  - `corepack pnpm run build`（`tsc --noEmit && vite build`）：通过（exit 0，660ms）。
  - `node --test tests/launchArgs.test.mjs`：2/2 通过。
- **Headless Edge 1920×1080 真实编译前端 E2E 与截图验收（模拟 Tauri IPC 契约）**：
  - `node tests/build-preview.mjs ...` + `node tests/verify-real-ui.mjs`：32/32 断言通过，零未捕获运行时异常（exit 0）。
  - 验收产物（工作区内 `artifacts/ui-verify/`，已被 `.gitignore` 忽略不提交）：
    - 结果清单：`artifacts/ui-verify/verification-results.json`
    - 17 张全分辨率 1920×1080 截图：`artifacts/ui-verify/shots/01-boot-builtin.png` 至 `17-setup-after-boot.png`，逐张人工视觉核对并与 `<project>/.worktree/design-original-polish-20261201/artifacts/design-polish/shots/` 认可参考稿比对。

### 已知数据缺口（诚实呈现，未伪造）
- **游戏库「最近添加」排序**：后端 `Catalog` / `GameView` 当前无入库时间字段 `addedAt`，因此游戏库只提供 4 种有真实后端数据支撑的双向排序（最近游玩、名称、游玩时长、奖杯进度），不伪造入库时间。
- **游玩记录卡「会话次数」**：后端 `ArchiveView` 提供 `historyStart` 与 12 个月 `months` 统计但未记录游玩次数 `sessions`，因此后排游玩记录卡字幕诚实展示 `记录始于 YYYY-MM-DD · 过去 12 个月`（或 `过去 12 个月`）。

### 已验证与未验证边界（如实区分）
- **已实测**：Rust `shell-core` / `modular-shell-console` 设置持久化、魔数与大小校验、托管目录复制、源文件删除后持久化、`ms-media` 协议允许列表与能力权限；真实编译产物 `console/ui/dist` 在 Chromium/Edge 1920×1080 下的 DOM 布局、交互状态机、Canvas+MediaRecorder 生成的真实 WebM 视频解码与自然播放结束衔接、错误回退、A/B 笔记隔离、失败留稿与重试。
- **未在本次环境实测（需主会话或实机联调确认）**：
  - 真实 Tauri 桌面宿主进程 + Windows WebView2 + `ms-media://` 原生 Range 206 流式播放 H.264 MP4 与 WebM 本地大视频及 WebView2 自动播放音频策略实机表现；
  - Windows 原生 `rfd` 文件选择对话框交互；
  - 物理 DualSense / Xbox 手柄经 SDL/XInput 的实机导航与按键重复手感；
  - 既有文档 `console-backend-reliability-20261130.md` 已记录的 7 项非交互环境 DPAPI 凭据测试与 3 项 Session-0 窗口/DWM 句柄测试（不在本任务范围，未改动相关生产逻辑）。

## 主会话验收与修正（2026-12-01）

- 独立核对配置持久化/媒体注册、启动生命周期、真实界面截图与认可稿；主线比子分支基点仅多主会话计划提交，集成预演无冲突。
- 复现并修复启动预览淡出期间的快捷键穿透：旧实现提前卸载 Boot 输入处理，按 P 会打开背后的电源菜单。现在整个淡出期间仍消费输入；新增同一实际 React DOM 回归，修复前失败、修复后通过。
- 自定义视频/图片尚未解码显示时保留品牌画面，移除素材容器的提前黑底。启动设置文案改为面向用户的简明说明。
- 独立重新执行 TypeScript/Vite 构建及 Headless Edge 33 项交互检查，全部通过、零未捕获异常。重新执行 commands::settings::tests 8 项通过（host target 有既有 CRT 链接警告，未阻断测试）。没有修改后端实现。
- 素材导入的 Rust 测试验证格式头、大小、文件复制、原配置保留与保存失败回滚；完整编码解码由前端播放器处理，不能将格式头校验描述为完整视频解码验证。头部合法但编码不可播放的素材会在播放时回退内置画面，旧自定义素材已在成功导入时替换。
- 更新截图及交互结果位于 artifacts/ui-verify/；acceptance-review.html 为六个实际编译界面的可切换截图页。未生成新发布 EXE，未操作真实游戏、电源、显示器或物理手柄。
