# Console 实机反馈第二批改造计划（#2 / #3 / #4 / #5）

## 范围与目标

基于 `main@dbae81b`（已完成 #1 设置页及同类容器焦点框裁剪修复），落地以下 4 项实机反馈改造：

1. **#2 免 API Key Steam 数据拉取**：首次安装默认开启 Steam 扫描；自动读取本机 `loginusers.vdf` 识别当前已登录账号；本地读取 `localconfig.vdf` 游玩时长与最近游玩；免 Key 解析 `appcache/stats/UserGameStats*.bin` 本地成就/奖杯并叠加公开免 Key 稀有度接口与商店类型标签；API Key 降级为纯可选高级项（仅用于未安装远端库同步）。
2. **#3 启动时后台静默拉起 Steam**：开启 Steam 扫描且启用「启动时后台启动 Steam」（默认开启）时，应用启动后异步检测 `steam.exe`；未运行时以 `-silent` 静默托盘拉起，不抢全屏焦点、不阻塞首屏。
3. **#4 补齐缺失动画效果**：
   - 顶栏（`TopBar.tsx`）：`layoutId` 弹簧滑动焦点框与柔光胶囊底板、聚焦缩放亮度与按下回弹、分区激活指示过渡、进出顶栏柔和过渡；
   - 首页（`Home.tsx` / `HomeInfo.tsx` / `HomeHub.tsx`）：单游戏动态主色光晕（`.game-halo` + 左下角环境色晕，按封面主色平滑过渡 `--glow`）、横条切回重触发回弹与焦点过渡、操作按钮行与游戏主页卡片 `layoutId` 滑动焦点框与轻盈抬升、空库按钮补齐焦点环与导航态；统一遵守 `.reduced` 与 4K 性能保护。
4. **#5 网络简单切换（标准用户免提权）**：在控制中心「网络」按钮弹出快捷浮层，并在设置 →「网络与存储」提供同源切换：当前连接状态、已保存/周围 Wi-Fi 列表（一键连已保存、OSK 输密码连新 Wi-Fi、断开、刷新扫描）、系统代理一键开关（`HKCU Internet Settings ProxyEnable`），保留 Windows 高级网络设置跳转。

## 公共契约（冻结）

### 1. Settings 新增与默认值变更
- `PlatformSources::default()`：`steam = true, epic = false, xbox = false, local = true`。
- `StoredSettings` / `SettingsView` / `SettingsPatch` 新增字段：`autoStartSteam: boolean`（默认 `true`；仅 `main` 窗口可写）。

### 2. 新增 IPC 命令（Tauri）
- `steam_list_local_accounts() -> Read<SteamLocalAccountView[]>`（`main` 窗口）：
  - `SteamLocalAccountView`: `{ steamId64: string, accountName: string, personaName: string, mostRecent: boolean }`
- `network_get_status() -> Read<NetworkStatusView>`（`main` + `overlay` 窗口）
- `network_scan_wifi() -> Read<NetworkStatusView>`（`main` + `overlay` 窗口）
- `network_connect_wifi(ssid: string, password: string | null) -> Read<NetworkStatusView>`（`main` + `overlay` 窗口）
- `network_disconnect_wifi() -> Read<NetworkStatusView>`（`main` + `overlay` 窗口）
- `network_set_proxy(enabled: boolean, server: string | null) -> Read<NetworkStatusView>`（`main` + `overlay` 窗口）
- `InvalidatedDomain` 新增 `"network"`。

#### `NetworkStatusView` 结构
```ts
export interface WifiNetworkView {
  ssid: string;
  signalPercent: number;
  secured: boolean;
  connected: boolean;
  saved: boolean;
}
export interface ProxyConfigView {
  enabled: boolean;
  server: string | null;
}
export interface NetworkStatusView {
  online: boolean;
  connectionKind: "ethernet" | "wifi" | "offline" | "other";
  activeAdapter: string | null;
  activeWifiSsid: string | null;
  wifiAvailable: boolean;
  wifiNetworks: WifiNetworkView[];
  proxy: ProxyConfigView;
}
```

## 验收标准
1. Rust workspace 全部单元测试、新增解析/网络/启动单元测试、`cargo fmt --check`、`cargo clippy -- -D warnings` 全部通过；
2. `console/ui` `corepack pnpm@10.34.9 build` 零错误通过；
3. 本机实测验证：使用 `<steam-directory>` 数据可在零 API Key 下解析到已登录账号、已安装游戏、本地时长与 `.bin` 成就；
4. `scripts/build-console.ps1` 全量打包发布至 `artifacts/console/ModularShell.Console.exe` 且清单 SHA-256 校验通过。

## 进度
- [x] 方案设计与契约冻结
- [x] 后端实施（#2 免 Key Steam 数据 + #3 静默拉起 Steam + #5 Windows 网络切换）
- [x] 前端动画补齐（#4 顶栏与首页选中效果）
- [x] 前端功能接线（#2/#3 Steam 设置与零 Key 奖杯引导 + #5 网络快捷切换与设置页）
- [x] 联合构建、全量验证、发布至 `artifacts/console` 并提交检查点

## 验证记录
- 本机只读实测（`<steam-directory>`）：零 API Key 解析出 5 个本机账号、14 款已安装游戏（Complete）、154 条本地游玩记录、28 对本地 `.bin` 成就文件共 1,708 项成就（901 项已解锁）。
- 全量发布脚本 `scripts/build-console.ps1` 退出码 `0`：`tsc --noEmit`、`vite build`、`cargo fmt`、`cargo clippy -D warnings`、Rust workspace 全部测试（0 失败，9 项既有环境依赖测试忽略）、NSIS 安装包（4.89 MiB）与 `artifacts/console` 安装清单 SHA-256（`293FF464EF943876EFF10EDF9895C75035964086218E8346949E12FFF991B94F`）均校验通过。
- 未覆盖项（需实机交互确认）：Steam 未运行时后台 `-silent` 拉起表现、Wi-Fi 实机连接/断开与代理写入、商店标签/稀有度在线接口联调、顶栏与首页选中动画主观手感。
