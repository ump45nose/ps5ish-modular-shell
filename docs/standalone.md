# Modular Shell Windows 64 位独立版指南

Modular Shell 独立版是一个基于 `.NET 8 (Windows x64)` 的全屏游戏大厅应用，保留现有 PS5 风格视觉、动态背景/预告预览、独立插件体系与奖杯界面，脱离 Playnite 宿主直接运行。

## 能力边界

| 能力 | 独立版支持范围 | 说明 |
| --- | --- | --- |
| Steam 游戏库（主力） | 本地已安装自动扫描 + 可选远端已购未装同步 | 解析本地 `libraryfolders.vdf` 与 `appmanifest_*.acf`；配置 Steam API Key 与 SteamID64 后可同步未安装库并通过 `steam://install/` 触发安装 |
| Epic Games | 免登录，仅扫描本机已安装游戏 | 读取 `C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests\*.item`，通过 `com.epicgames.launcher://` 协议启动 |
| Xbox / Microsoft Store | 免登录，仅扫描本机已安装游戏 | 扫描各盘 `XboxGames\*\Content\MicrosoftGame.config` 并关联系统已安装应用包，通过 `explorer.exe shell:AppsFolder\<AUMID>` 启动 |
| 手动本地游戏 | 本地可执行文件自定义条目 | 保存在 `<UserDataRoot>/standalone/catalog.json`，支持自定义启动参数、工作目录与封面/背景 |
| 通用手柄输入 | SDL2 通用映射（DualSense 蓝牙/有线、PS4、Switch Pro、Xbox） | 优先加载应用目录下 `runtimes/win-x64/native/SDL2.dll`，缺失或关闭时自动回退内置 XInput；游戏运行或失焦时自动暂停大厅轮询 |
| Steam 奖杯直连 | 复用现有 PS5 风格奖杯首页摘要与详情页 | 直接调用 Steam 公开接口合并玩家成就、定义与全服解锁率（<=5% 金、<=20% 银、其余铜，全解锁触发白金扫光），支持本地原子缓存与断网回退 |
| 独立插件与媒体能力 | 保留 6 个可选模块（Demo / LocalMusic / LocalVideo / LocalAssets / Achievements / Emby） | 插件超时或初始化异常自动隔离，不阻断游戏首页浏览与启动 |

> Epic、Xbox 与手动本地游戏不包含跨平台云端登录与远端奖杯同步；如需其他商店云端库集成，可继续使用原 Playnite 扩展版。

## Windows 64 位一键构建

### 前置条件
- Windows 10/11 64 位
- .NET 8 SDK（运行独立产物需安装 .NET 8 Desktop Runtime x64）
- Python 3（用于合成主题界面提示音 `scripts/generate-audio.py`）
- PowerShell 7（`pwsh`）或 Windows PowerShell 5.1

### 构建命令

在仓库根目录执行：

```powershell
# 完整构建、运行单元测试、恢复 Windows x64 运行时并组装到 artifacts/standalone/
pwsh -NoProfile -File scripts/build-standalone.ps1
```

常用参数：

```powershell
# 指定构建配置（默认 Release）
pwsh -NoProfile -File scripts/build-standalone.ps1 -Configuration Debug

# 跳过单元测试
pwsh -NoProfile -File scripts/build-standalone.ps1 -SkipTests

# 离线或跨平台仅验证托管程序集、插件、主题与许可组装（跳过外部运行时下载）
pwsh -NoProfile -File scripts/build-standalone.ps1 -SkipRuntimeRestore

# 自定义输出目录（默认 artifacts/standalone）
pwsh -NoProfile -File scripts/build-standalone.ps1 -OutputRoot "D:\Releases\ModularShell"
```

构建完成后会在输出目录生成 `standalone-manifest.json`，记录版本号、构建时间、配置及每个文件的相对路径与 SHA-256 哈希，并自动校验产物中不包含 `Playnite.SDK.dll`。

### 独立目录结构

```text
artifacts/standalone/
├── Shell.Standalone.App.exe             # 独立大厅主程序（Win64）
├── Shell.Standalone.App.dll             # 主程序托管程序集及 runtimeconfig/deps
├── Shell.Contracts.dll / Shell.Core.dll / Shell.Standalone.Core.dll
├── Shell.QuickPanel.exe                 # 独立快捷面板进程
├── runtimes/win-x64/native/             # SDL2.dll 与许可文件（完整恢复时）
├── plugins/
│   ├── Achievements/                    # Achievements.dll + plugin.json + trophies.xaml
│   ├── Demo/                            # Demo.dll + plugin.json
│   ├── Emby/                            # Emby.dll + plugin.json + WebView2 托管与 x64 loader
│   ├── LocalAssets/                     # LocalAssets.dll + plugin.json + tools/（ffmpeg/ffprobe/yt-dlp/node）
│   ├── LocalMusic/                      # LocalMusic.dll + plugin.json
│   └── LocalVideo/                      # LocalVideo.dll + plugin.json + runtime/（LibVLC x64）
├── themes/                              # 布局/组件 XAML、配色/动效 JSON 与 audio/ 音效音乐
├── scripts/                             # maintenance-ui.ps1 / cache.ps1 / assets.ps1 / config-snapshot.ps1
├── third-party/                         # 第三方开源许可与 NOTICE.md / THEME-MUSIC.md
└── standalone-manifest.json             # 产物文件清单与 SHA-256 校验摘要
```

## 启动参数与快捷键

### 启动参数

```powershell
Shell.Standalone.App.exe [--data <目录>] [--windowed] [--safe]
```

- `--data <目录>` / `--data=<目录>`：指定用户数据根目录；省略时默认为 `%LocalAppData%\ModularShell`。
- `--windowed`：以 `1280×760` 窗口化模式启动，临时覆盖配置文件中的全屏启动项。
- `--safe`：安全模式启动，跳过所有外部插件与外部主题包，仅使用内置安全布局与基础游戏库浏览/启动。

### 快捷键与窗口菜单

- `F11`：在无边框全屏与窗口化模式之间切换。
- `Ctrl+Alt+P`：拉起独立快捷面板（`Shell.QuickPanel.exe`）。
- 右键窗口空白处可打开宿主菜单（切换全屏、重新扫描游戏库、启动快捷面板、退出）。
- 未处理异常会自动记录到 `<UserDataRoot>/standalone/crash.log`。

## Steam 密钥与数据配置路径

独立版配置文件位于：

```text
<UserDataRoot>/standalone/settings.json
```

默认完整路径为 `%LocalAppData%\ModularShell\standalone\settings.json`。示例：

```json
{
  "schema": 1,
  "steamApiKey": "你的_Steam_Web_API_Key",
  "steamId64": "你的_17位_SteamID64",
  "scanSteam": true,
  "scanEpic": true,
  "scanXbox": true,
  "startFullscreen": true,
  "enableSdlGamepad": true,
  "autoSyncOwnedSteam": false
}
```

- `steamApiKey` 与 `steamId64`：用于 Steam 奖杯直连查询及可选远端已购游戏同步（需将 Steam 个人资料中的“游戏详情”设为公开）。未填写时本地已安装游戏扫描与已缓存的奖杯仍可正常使用。
- `autoSyncOwnedSteam`：设为 `true` 时，启动后会自动拉取 Steam 已购未装游戏并缓存到本地库。
- `enableSdlGamepad`：默认 `true`；设为 `false` 时关闭 SDL2 轮询，仅使用内置 XInput。

其他独立版用户数据文件（均位于 `<UserDataRoot>/standalone/` 下）：
- `catalog.json`：手动添加的本地游戏、收藏/隐藏标记、累计游玩时长、最近游玩时间与远端 Steam 已购缓存。
- `trophies/<appid>.json`：按 Steam AppID 存放的奖杯本地原子缓存（断网或限流时自动回退）。
- `crash.log`：未处理异常诊断日志。

## 与原 Playnite 扩展的共存关系

- **独立构建与零依赖冲突**：独立版由 `ModularShell.Standalone.sln` 与 `scripts/build-standalone.ps1` 构建，不依赖也不打包 `Playnite.SDK.dll`；原 Playnite 扩展继续由 `build.ps1` 与 `scripts/package.ps1` 构建打包。
- **数据完全隔离**：独立版默认读写 `%LocalAppData%\ModularShell`，不会修改 Playnite 安装目录、扩展配置或 Playnite 游戏库数据库。
- **可同时安装共存**：同一台 Windows 电脑可以同时保留 Playnite 扩展版与独立版，按需切换或并行测试。
