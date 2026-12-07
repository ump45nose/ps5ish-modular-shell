# SOFALUD 测试包（2026-12-03）

## 范围与来源

用户要求打包当前主线。来源提交 6307963，包含已合并的原版精修 UI、自定义启动视频/图片和 SOFALUD 品牌。构建前已跟踪文件干净；既有未跟踪 .worktree/、design/icons/sizes/ 原样保留。

## 构建与验证

- 原始 scripts/build-console.ps1 在前置检查拒绝当前 Session 0 / 非交互桌面，未执行正式发布。未修改脚本或发行门槛。
- 独立执行 Tauri Release + NSIS 构建，源码快照 artifacts/package-20261203/source，复用 console/target 缓存，编译退出码 0。构建输出分别记录于 release-stdout.log / release-stderr.log。
- Windows x64、Tauri CLI 2.12.6；TypeScript/Vite 构建、Rust fmt --check、启动参数测试 2/2 通过。Vite 大包提示与链接器既有 LNK4098 警告保留。
- 复用项目 Assert-Amd64、Assert-SdlExports、Assert-ConsoleManifest 校验函数：EXE 架构、SDL 必需导出、全部 8 项文件尺寸/SHA-256 与目录清单验证通过。包含 EXE、SDL 和许可证、yt-dlp、3 个插件清单及 NSIS 安装包；另有清单文件。
- 已生成 artifacts/SOFALUD-test-20261203 及同名 ZIP，现有 artifacts/console 安装与用户数据未改动，未启动程序或安装器。

## 交付边界

本包可直接打开 ModularShell.Console.exe；移动时保留整个目录，需 Windows WebView2 Runtime。安装器位于 installer/SOFALUD_0.1.0_x64-setup.exe。

真实桌面窗口/DWM、DPAPI 与物理设备联调没有在本次后台会话执行。此前 7 项 DPAPI 环境问题未据此宣称修复；本包是测试构建，不标记为完整发行门槛通过。

## 产物

- EXE：24,346,624 字节。
- NSIS：30,025,541 字节。
- ZIP：62,426,624 字节。
- 完成源码编译、NSIS、整包验证和 ZIP 交付；清单保留来源提交与测试包标记。