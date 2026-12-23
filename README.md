<p align="right">
  <b>简体中文</b> · <a href="README.en.md">English</a>
</p>

<p align="center">
  <img src="design/icons/sofalud-icon.png" width="104" alt="SOFALUD">
</p>

<h1 align="center">SOFALUD</h1>

<p align="center">
  <b>把 PC 游戏库和影视，搬上客厅大屏。</b><br>
  坐在沙发上，一个手柄就能逛完整个游戏库和家庭影院。<br>
  <sub>Your PC game library and media, made for the living room.</sub>
</p>

<p align="center">
  <b><a href="https://github.com/ump45nose/ps5ish-modular-shell/releases">下载 v0.1.0 发行版</a></b> ·
  <a href="docs/promo/sofalud-promo.mp4">观看 61 秒宣传片</a> ·
  Windows 10/11 x64 · WebView2 Runtime
</p>

[![SOFALUD 61 秒宣传片](docs/promo/sofalud-demo.gif)](docs/promo/sofalud-promo.mp4)

> **版本说明**：SOFALUD 是基于 Rust + Tauri v2 构建的 Windows 独立客厅大屏主机外壳，现已发布 **v0.1.0** 安装包与便携版（见 [GitHub Releases](https://github.com/ump45nose/ps5ish-modular-shell/releases)）。

---

## 为什么放在客厅大屏

### 选中哪款，整面墙就是哪款

横向移动封面轨道，整屏背景美术与游戏标志同步切换，坐远一点也能一眼认出。进入主界面前支持内置主机启屏，也可以导入自己的本地视频或图片作为开机画面。

![首页封面轨道切换](docs/promo/feature-home-rail.gif)

### 预告和原声，自己会来

按 85 英寸 4K 客厅标准自动补齐官方背景、预告片与游戏原声，低清素材不进正式背景。停在首页即可自动播放官方预告，预告播完自动恢复背景音乐；下滑进入游戏主页还能直接听环境主题音、看官方更新公告与 DLC。

![首页自动预告与游戏原声](docs/promo/feature-trailer.jpg)

### 两百款游戏，铺满一面墙

统一收纳 Steam、Epic Games、Xbox 与本地游戏，多行海报墙一眼铺开，支持按已安装、收藏、合集、平台与类型筛选排序，也可自由切换方形/竖版封面密度。点进游戏主页就能查看游玩时长与留给下次的个人笔记，不用切回桌面翻启动器。

![游戏库多行海报墙](docs/promo/feature-library.jpg)

### 每一座奖杯，都摆得出来

独立跨平台「奖杯柜」汇总 Steam、PlayStation (PSN)、Xbox Live 与 Epic Games 的奖杯等级与完成度：已白金的游戏摆上发光白金展台，「即将白金」实时提醒还差几座，PSN 奖杯独立展示不混入 PC 游戏库。

![跨平台奖杯柜](docs/promo/feature-trophies.jpg)

<sub>截图中的奖杯与游戏数据为演示示例。</sub>

### 打完一局，接着看片

顶栏按 `L1 / R1` 即可从「游戏」切到「媒体」页，内置 **EmbyView**（客厅全屏客户端）与 **Emby 网页** 两个媒体服务插件。按下 `×` 全屏拉起 EmbyView 逛片库、看 4K 影视，看完按返回退出即自动回到 SOFALUD 媒体页，焦点落回原卡片并恢复背景音乐。

![SOFALUD 媒体页（EmbyView 与 Emby 网页插件）](docs/promo/feature-media.jpg)

---

## 还有这些

![主题预设与手柄优先体验](docs/promo/feature-themes.jpg)

| 能力 | 一句话 |
| --- | --- |
| 客厅配色与动效 | 内置 `PS5 原色`、`Midnight` 与 `Ember` 三套配色，支持动态主题色、焦点动效与焦点光带 |
| 手柄优先体验 | 最多热插拔 4 支手柄（DualSense、Xbox、Switch Pro 等），底栏全程给出清晰按键提示 |
| 自定义开机画面 | 支持内置启屏或导入本地 MP4 / WebM / 图片，副本托管保存不怕源文件移动 |
| 多平台账号同步 | 内嵌官方登录 Steam、PSN、Xbox Live 与 Epic Games，凭据经 Windows DPAPI 本机加密 |
| 游戏内控制中心 | 游戏前台按 `Ctrl+Alt+Home` 或手柄 `View+Menu` 呼出，快速切换音频输出、查看笔记 |
| 真实帧率与硬件遥测 | 通过 Windows ETW 零注入采集 FPS / 1% Low，动态读取 AMD / NVIDIA 官方库展示 GPU 状态 |
| 媒体相册与壁纸墙 | 统一管理游戏截图、本地导入壁纸与自动拉取的官方画集 |
| 独立共存与平滑迁移 | 与旧版 .NET 独立版及 Playnite 扩展共存，首次启动只读导入旧数据、不破坏原配置 |

---

## 安装与从源码构建

前往 [GitHub Releases](https://github.com/ump45nose/ps5ish-modular-shell/releases) 下载 `SOFALUD_0.1.0_x64-setup.exe` 安装包（或解压便携版 ZIP 后直接运行 `ModularShell.Console.exe`，需 Windows 10/11 x64 与 Microsoft Edge WebView2 Runtime）。也可从源码在本机构建：

<details>
<summary>从源码构建 SOFALUD（Windows 10/11 x64）</summary>

前置条件：
- Windows 10/11 64 位，原生 PowerShell 5.1 或 7（请勿在 WSL 内调用 Linux 工具链）
- Microsoft Edge WebView2 Evergreen Runtime（运行时依赖）
- Rustup MSVC x64 工具链（含 `x86_64-pc-windows-msvc`、`rustfmt`、`clippy`）与 Visual Studio MSVC Build Tools + Windows SDK
- Node 24 与 Corepack（工程锁定 pnpm `10.34.9` 与 Tauri CLI `2.12.6`）

```powershell
# 在仓库根目录一键构建、测试并发布到 artifacts\console
powershell.exe -NoProfile -File .\scripts\build-console.ps1
```

构建完成后可从 `artifacts\console\ModularShell.Console.exe` 启动，安装包位于同目录 `installer\` 下。详细架构、输入键位与故障处理见 [docs/console.md](docs/console.md)。

</details>

- 原 .NET 独立版构建与使用见 [docs/standalone.md](docs/standalone.md)。
- 旧版 Playnite 扩展（Modular Shell 0.8.0，含构建安装、使用入口、验证边界与背景音乐署名）见 [docs/modular-shell-0.8.md](docs/modular-shell-0.8.md)。

---

## 数据与隐私

- 领域数据与个人笔记保存在本机 `%LocalAppData%\ModularShell\console\`，WebView2 运行缓存独立存放，与安装目录分离。
- 多平台登录凭据使用当前 Windows 用户的 DPAPI 加密持久化，不向任何第三方中转服务器上传账号信息。
- 游戏背景、官方预告与原声按需从公开官方源拉取并缓存于本机，不随安装包分发第三方游戏素材。

---

## 了解更多与署名

- [Console 运行与能力边界](docs/console.md) · [开发顺序与架构说明](docs/DEVELOPMENT.md)
- [4K 自动素材机制](docs/automatic-media-4k.md) · [影视网页入口说明](docs/media-web-20260911.md)
- 第三方运行时与依赖许可（LibVLC LGPL-2.1、FFmpeg、yt-dlp、Node.js、Playnite SDK 等）：[third-party/NOTICE.md](third-party/NOTICE.md)
- 旧版主题默认背景音乐署名（*Dreams Become Real* — Kevin MacLeod, CC BY 4.0）：[third-party/THEME-MUSIC.md](third-party/THEME-MUSIC.md)
- 宣传素材中的真实游戏与影视美术版权归各自发行商及权利人所有。
