# SOFALUD v0.1.0 主线合流与发布记录（2026-12-23）

## 1. 范围与目标

将当前开发周期内的全部活跃特性分支与主工作区改动统一合流至公开主线 `main`，清理冗余本地工作树与废弃分支，完成全量自动化测试与 Windows x64 正式版构建校验，并推送 `v0.1.0` 标签与发行资产（NSIS 安装包、便携版 ZIP 与 SHA-256 校验清单）。

纳入本次 `v0.1.0` 合流的四大模块：

1. **多平台账号与奖杯同步加固**（合流自 `fix/account-sync-20261204`）
   - Xbox Live 令牌续期诊断、成就 100 项分页拉取与 `titlehub` / `v4` 稀有度解析。
   - PSN 内嵌登录域名恢复兼容、Cookie 重放修复、浏览器 `NPSSO` 令牌回退登录（`accounts_submit_psn_npsso`）与档案/奖杯同步修复。
   - Steam 认证态 React SSR 成就页（`/achievements/{app}?l=schinese`）解析、同源重定向保持及异常零解锁缓存保护。
   - Epic Games 跨入口游戏去重与成就同步稳定化。
2. **客厅媒体中心与外部应用交接**（合流自 `feat/embyview-sofalud`）
   - 内置 `embyview`（客厅全屏客户端）与 `emby-web`（网页端）媒体插件清单（`console/plugins/`）。
   - 新增顶栏「游戏 / 媒体」一级分区与 `Media.tsx` 媒体屏幕，支持外部全屏应用焦点交接、BGM 退避恢复与顶栏胶囊指示器对齐。
3. **PS5 风格 3D 奖杯资产、白金庆典与游戏库海报墙**
   - 升级四阶 3D 奖杯图标、十阶奖杯等级徽章与稀有度金字塔视觉组件（`TrophyIcon`、`PlatinumCelebration`、`PlatinumParticles`）。
   - 升级游戏库多行海报墙（`LibraryPosterWall`）与游戏详情展示（`HomeHub`、`HomeInfo`、`Cabinet`）。
4. **1080p60 主机启屏动画与 PS5 粒子波前空间转场**
   - 内置 `sofalud-boot.webm`（1920×1080 @ 60fps VP9 + Opus，3.35s PCHIP 单调三次变速曲线与 `1.65s` 耀斑峰值对齐）及 `sofalud-emblem.webp`。
   - `Ps5BootTransition` 复刻 PS5 启屏进入主界面的视觉转场：左上 42° 暖金羽化体积光束、左下冷青地面雾气、徽章粒子涡旋碎裂、62° 斜向空间波前擦除遮罩（不黑屏中断视频）及 S 型金色散景光斑粒子流，配合首页封面轨道自左向右级联入场。

## 2. 关键决定

- **公开主线隐私基线**：以公开远端 `origin/main` 为快进基线合流特性提交，全仓清查并剔除本机硬编码路径与测试个人账号标识，不引入早期私有本地历史。
- **CSP 合规内置启屏媒体**：保持 `console/src-tauri/tauri.conf.json` 的严格 `media-src 'self' ms-media: http://ms-media.localhost` 策略，采用 Vite 静态打包 VP9 + Opus WebM 资源从 `'self'` 直出，兼顾安全策略与无 Media Foundation H.264 解码器环境的开箱即用。
- **工作区收敛**：清理全部已合并/废弃特性分支及项目内临时 `.worktree/`，在 `.gitignore` 中固化 `.worktree/` 忽略规则。

## 3. 验证标准与结果

| 检查项 | 命令 / 方式 | 结果 |
| --- | --- | --- |
| 前端类型检查与生产构建 | `corepack pnpm run build` (`tsc --noEmit && vite build`) | 通过（0 错误） |
| 前端单元测试 | `node --test tests/launchArgs.test.mjs tests/mediaBgm.test.mjs` | 5 / 5 通过 |
| 1920×1080 真实 UI 回归验证 | `node tests/build-preview.mjs` + `node tests/verify-real-ui.mjs` | 33 / 33 通过，0 运行时异常 |
| 媒体页与插件交互 E2E 验证 | `node tests/verify-media-ui.mjs` | 10 / 10 通过，0 运行时异常 |
| 启屏与 PS5 粒子转场逐帧验证 | 60.00 FPS 确定性虚拟时钟逐帧采样（324 帧） | 通过，斜向空间擦除无黑屏断层 |
| Rust 格式与静态检查 | `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets` | 通过（业务 crate 0 警告） |
| Rust 全工作区测试 | `cargo test --locked --workspace --target x86_64-pc-windows-msvc` | 全量通过，0 失败（14 项需物理交互桌面的用例按预期标记 `ignored`） |
| Windows x64 正式封包与清单校验 | `powershell.exe -NoProfile -File .\scripts\build-console.ps1` | 通过，PE 架构、SDL2 导出符号与清单 SHA-256 全部校验一致 |

> 未在自动化中覆盖的边界：物理 DualSense / Xbox 手柄外设震动手感与实体客厅电视 HDR 观感，需在真机桌面环境按需抽检。

## 4. 发行产物校验值（v0.1.0）

输出目录：`artifacts/releases/v0.1.0/`

- `SOFALUD_0.1.0_x64-setup.exe`（33,199,287 字节）
  - SHA-256: `bb984ceb9d6fa0bcd7ec72d1c8fad5b014cb5a77afe26780bfd71636d717f56c`
- `SOFALUD_0.1.0_x64-portable.zip`（35,622,702 字节）
  - SHA-256: `0aca0c316ef80421fcde516c7e83e4ec01967b82482a4617774680221f5dd0df`
- `console-manifest.json`（2,663 字节）
  - SHA-256: `2ae3fae12db0deab3239b9a6954055669c1ab62fae051a7c1acd46b42f57c0b6`

## 5. 进度

- [x] 主工作区改动归档提交与多分支冲突解决合流
- [x] 冗余工作树、临时目录与无用资产清理
- [x] 全量前端/Rust 验证与 `v0.1.0` 安装包、便携包构建校验
- [x] 记录 `docs/plans/` 交付文档，推送 `main`、`v0.1.0` 标签并发布 GitHub Release
