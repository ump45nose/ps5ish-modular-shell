# Console 稳定性止血、媒体插件体系与多平台账号登录路线图

## 总体分期

### Phase 0 — 立即止血包（当前实施）
1. **3 个 UI 交互缺陷修复**：
   - 顶栏快速连按方向键不再出现双焦点圈（移除 `TopBar.tsx` 单按钮独立的 `<AnimatePresence>`，保证 `LayoutGroup` 内严格唯一 `layoutId="topbar-focus"` / `"topbar-focus-pill"`）；
   - 顶栏网络图标可聚焦与触发（`TOP_ITEMS` 加入 `"network"`，`Home.tsx` 与 `Media.tsx` 选中后直接打开 `NetworkSheet`）；
   - 设置页超长列表方向键自动滚动跟随（`Settings.tsx` 左侧分类与中间设置项，及同类滚动容器 `GameConfig.tsx`、`AddLocal.tsx`、`Captures.tsx`、`NetworkSheet.tsx` 统一接入平滑聚焦滚动，保留焦点框留白并遵守 `.reduced`）。
2. **奖杯页 3 分钟卡顿与网络阻塞根治**：
   - `SteamHttpClient::fetch_trophy_icon` 优先命中 `<data_root>/cache/trophy_icons/<sha256>.{png,jpg,webp}` 本地缓存（命中零网络请求）；
   - `trophies_get_game` / `trophies_refresh` 不再同步串行等待缺失图标下载：立即返回完整成就文本、进度与已缓存图标；缺失图标交后台有限并发池（6 并发，单请求超时 8s）拉取，完成后发送 `InvalidatedDomain::Trophies` 通知前端静默更新图标；
   - `SteamApi::global_percentages` 增加本地 7 天磁盘缓存（`<data_root>/cache/global_percentages/<appid>.json`）与紧超时（5s），避免外网慢导致进入奖杯页阻塞；
   - `SteamHttpClient` 动态感知 Windows 当前用户系统代理变更（`HKCU Internet Settings ProxyEnable` / `ProxyServer`），在网络切换或代理切换后无需重启应用即可自动走新代理或直连；
   - 修复 `start_store_metadata` 写入 `catalog.facts.tags` 后漏更新内存 `snapshot.games[i].genres` 的缺陷，使商店标签实时推到界面；
   - 改造 `trophies_get_cabinet` 直接聚合本机 `appcache/stats/` 下当前账号的**全部** `.bin` 成就文件（含已缓存 `.json` 与尚未点开过的本地 `.bin` 游戏），无需逐个点开游戏即可在奖杯柜展示全量本地奖杯。

#### Phase 0 增量契约
- `InvalidatedDomain` 新增 `"trophies"`（Rust `InvalidatedDomain::Trophies`）。
- `CabinetGame` 新增可选字段 `title: Option<String>`（TS `title?: string | null`，当该游戏不在已安装库中时由 `UserGameStatsSchema_<appid>.bin` 的 `gamename` 或缓存提供名称，避免显示原始 `steam:<appid>`）。

---

### Phase 1 — 高清媒体管线 + 可插拔媒体插件体系 + Steam 一键扫码/网页登录
1. **完整游戏元数据与官方媒体管线**：
   - 保留 `store.steampowered.com/api/appdetails` 的完整字段：`short_description`、开发商/发行商、发售日期、评分、高清 `screenshots`、`background_raw`、`movies`（官方预告片 HLS/MP4）；
   - 首页右侧与详情视图完整展示游戏简介、开发商/发售日/标签；
   - 后台自动补齐高清封面/Hero/透明 Logo、自动缓存官方预告片、补扫 Steam `steamapps/music/` 已购原声带目录。
2. **插件化媒体增强架构（`plugins/`，设置页独立管理启停与状态）**：
   - 统一插件接口（Manifest + 沙箱边界 + 按需启用/禁用 + 超时/体积上限 + 失败隔离）：
     - `steamgriddb` 插件：拉取 4K 无字 Hero 大图、高清封面与透明 Logo；
     - `ytdlp-trailer` 插件（可选）：通过 `yt-dlp` 补齐或升级 4K 官方预告片；
     - `theme-bgm` 插件（可选）：自动抓取游戏主旋律 OST（KHInsider / `yt-dlp` 音频提取）缓存为 `game-media/<appid>/theme.mp3`。
3. **统一账号绑定中心（Phase 1：Steam 一键登录，淘汰手抓 API Key）**：
   - 内嵌 Tauri 登录窗口打开 Steam 官方登录页（支持手机 Steam App 扫码登录）；
   - Windows DPAPI 加密持久化会话凭证；
   - 登录后自动同步全账号所有已购游戏（含未安装）、全历史游戏完整成就与解锁时间、头像与昵称。

---

### Phase 2 — 多平台账号登录扩展
- 按统一账号绑定接口依次接入：
  1. **PlayStation (PSN)**：内嵌登录获取令牌，拉取真实 PSN 白金/金/银/铜奖杯与游玩记录；
  2. **Xbox Live**：微软 OAuth 2.0 → XSTS，拉取 Xbox/PC 成就、游戏库与时长；
  3. **Epic Games**：Epic OAuth，拉取云端已购游戏、Epic 成就与高清封面；
- 奖杯柜支持跨平台聚合与按平台筛选。

## 当前进度
- [x] Phase 0 前端（3 个 UI Bug + 奖杯增量刷新 + 奖杯柜标题兼容）
- [x] Phase 0 后端（奖杯页秒开 + 并发图标池 + 代理热感知 + genres 实时推送 + 全量本地奖杯柜）
- [x] Phase 0 全量构建验证、发布 `artifacts/console` 并提交检查点（`main@f15a02c`）
- [x] Phase 1 详细设计与实施（完整媒体管线 + 插件体系 + Steam 一键扫码登录 + 全量验证与发布）
- [x] Phase 2 多平台登录（PSN / Xbox / Epic）与奖杯柜跨平台聚合筛选（已合入 `main@cbafbb1`）

### Phase 1 验证记录
- `scripts/build-console.ps1` 退出码 `0`：`tsc --noEmit`、`vite build`（763ms）、Tauri Release + NSIS 安装包（5.52 MiB）、`cargo fmt`、`cargo clippy -- -D warnings`、全部 Rust 工作区测试（`modular_shell_console` 63 项 + `shell-win` 110 项 + `shell-core` 全量通过，0 失败，9 项既有环境依赖忽略）均通过。
- `artifacts/console` 安装清单 SHA-256 校验通过（`674CABA2AB6623A658152E1EE97BEDF2875384F5D55D6DBF83F7421E28409E50`），内置 3 个插件清单随目录部署至 `artifacts/console/plugins/`。
- 需实机交互验证项：Steam 扫码登录与私密资料云端同步、SteamGridDB / KHInsider / `yt-dlp` 实网素材抓取与播放、首页简介与插件管理界面体验。

### Phase 0 验证记录
- 本机只读实测（`<steam-directory>`）：奖杯柜全量聚合 **28 款游戏、1,708 项成就** 耗时约 **268ms**；
- `scripts/build-console.ps1` 退出码 `0`：`tsc --noEmit`、`vite build`（763ms）、`cargo fmt`、`cargo clippy -D warnings`、全部 Rust 工作区测试（含 `single_instance` 全部通过，0 失败，9 项既有环境依赖忽略）、NSIS 安装包（4.93 MiB）与 `artifacts/console` 清单 SHA-256（`1E9BC0441A565DF41F88C56DD41078DC946D07162E898D1B9A68FF4FA2DF3E6D`）均校验通过。

---

## Phase 1 冻结契约（媒体管线 + 插件体系 + 账号绑定中心）

### 1. `GameView` 扩展字段（向后兼容）
```ts
export interface GameView {
  // ...已有字段保持不变
  description?: string | null;
  developers?: string[];
  publishers?: string[];
  releaseDate?: string | null;
  metacritic?: number | null;
}
```
- `InvalidatedDomain` 新增 `"plugins"`、`"accounts"`。

### 2. 插件体系 IPC（`main` 窗口）
- 插件目录加载顺序：应用安装目录 `<exe_dir>/plugins/<id>/plugin.json`（随打包内置默认插件清单）与用户数据目录 `<data_root>/plugins/<id>/plugin.json`。
- 首批 3 个插件 ID：`steamgriddb`、`ytdlp-trailer`、`theme-bgm`。
```ts
export type PluginCapability = "artwork_4k" | "trailer_4k" | "theme_bgm";
export interface PluginView {
  id: string;
  name: string;
  description: string;
  version: string;
  capabilities: PluginCapability[];
  enabled: boolean;
  available: boolean;
  availabilityReason: string | null;
  requiresApiKey: boolean;
  hasApiKey: boolean;
  apiKeyMask: string | null;
  binaryPath: string | null;
  lastError: string | null;
}
```
- `plugins_list() -> Read<PluginView[]>`
- `plugins_set_enabled(id: string, enabled: boolean) -> Read<PluginView>`
- `plugins_update_config(id: string, apiKey?: string | null, binaryPath?: string | null) -> Read<PluginView>`
- `plugins_run_media_sync(gameId?: string | null) -> Commit`

### 3. 统一账号绑定中心 IPC（`main` 窗口）
```ts
export type AccountProvider = "steam" | "psn" | "xbox" | "epic";
export type AccountStatus = "connected" | "local_only" | "disconnected" | "coming_soon";
export interface AccountView {
  provider: AccountProvider;
  status: AccountStatus;
  accountId: string | null;
  displayName: string | null;
  avatar: string | null; // ms-media:// 本地缓存头像
  lastSyncedAt: string | null;
  syncedGamesCount: number;
  detail: string | null;
}
```
- `accounts_list() -> Read<AccountView[]>`
- `accounts_begin_login(provider: AccountProvider) -> Commit`（Steam 打开内嵌官方登录/扫码窗口；登录成功后 DPAPI 加密持久化 `access_token`，自动关闭窗口、刷新账号状态并触发全账号游戏库与成就同步）
- `accounts_disconnect(provider: AccountProvider) -> Commit`
- `accounts_sync(provider: AccountProvider) -> Commit`
