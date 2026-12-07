# 同步诊断可视化、多壁纸墙、HomeHub/HomeInfo 补齐、封面质量与奖杯页 BGM 修复计划

## 范围
1. **同步与下载修复 + 进度可视化**
   - 修复 Steam 扫码登录后云端游戏列表/成就同步失败（改为登录 `steamcommunity.com`，提高代理请求超时至 25s，增加 `dynamicstore` 兜底与脱敏错误诊断）。
   - 修复 SteamGridDB 响应超限报错（JSON 8 MiB / 图片 24 MiB，单候选失败自动跳过不中断整轮）与 `yt-dlp` 超时（`-N 8` 并发分片、超时与时长过滤）。
   - 新增 `sync_get_status` 命令与 `sync:progress` 实时事件，在设置页与顶栏直接展示账号同步和媒体插件同步进度、当前游戏与失败原因。
2. **HomeInfo / HomeHub 补齐与多壁纸墙管理**
   - 扩展 `StoreMetadata` / `GameFact` / `GameView`：补充手柄支持、中文语言/配音、单人/多人模式、分级年龄，商店截图缓存扩展到最多 8 张。
   - 后端每游戏拉取多张壁纸（Steam 商店截图 + SteamGridDB 高赞 heroes）存至 `game-media/{appId}/wallpapers/`，通过 `GameMedia.wallpapers` 暴露；新增原声曲目列表 `GameMedia.tracks`。
   - 新增 `captures_import_wallpaper`（Windows 原生文件选择并导入为本地截图/壁纸）与 `game_set_wallpaper_asset`（将自动拉取壁纸设为游戏背景或加入首页轮播壁纸），在 `Captures` 页面与用户上传/截图统一管理。
   - 重构 `HomeInfo` 右侧简介区（对齐设计稿，左对齐无黑框，出版商旁增加图标）；补齐 `HomeHub` 奖杯档位与 5 枚图标、2×2 壁纸/截图墙卡片、原声曲目列表卡片、12 个月沉浸档案柱状图卡片。
3. **平台 Icon 替换文本**
   - 将 Home 标题栏与元信息行的 `Steam` 等平台文字替换为清晰矢量 `PlatformIcon`。
4. **封面黑边与坏封面修复**
   - SteamGridDB `grids` 严格筛选 `600x900` 静态竖版高赞无杂框封面，禁止用横版 `header_image` 或 `1024x1024` 覆盖竖版封面；自动检测并替换历史非竖版坏缓存；前端封面轻微出血裁切消除边缘细黑线。
5. **奖杯页 BGM 无缝续播**
   - 将 BGM 播放控制器抽离到共享层（`lib/bgm.ts` + `App.tsx`），进入游戏奖杯页 / 沉浸档案 / 游戏配置时无缝续播当前游戏主题曲。

## 关键决定
- 所有新增持久化字段使用 `#[serde(default)]` 保证向后兼容；`store_meta` 缓存版本升至 `3` 自动补全新增元数据。
- 自动拉取壁纸存放在 `game-media/{appId}/wallpapers/`，用户上传/导入壁纸进入 `captures/` 索引，前端 `Captures` 与 `HomeHub` 统一展示与操作。
- 并行拆分：Rust 后端（`console/crates/*` + `console/src-tauri/*`）与前端（`console/ui/*`）按严格 DTO 契约并行实现，最后统一全量构建、测试与实机验证。

## 验收标准
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全通过。
- `pnpm build`（`tsc --noEmit && vite build`）通过，`scripts/build-console.ps1` 产出并校验 `artifacts/console`。
- 实测验证：Steam/插件同步可汇报实时进度与具体状态、多壁纸墙与导入可用、封面无黑边且为 2:3 竖版、HomeHub 4 张新卡片与 HomeInfo 出版商图标及平台图标齐全、进入奖杯页 BGM 持续播放不断音。

## 进度
- [x] 现场数据与日志探查，定位 5 项问题根因
- [x] 后端实现（同步修复与进度、多壁纸/导入/音轨、元数据扩展、封面筛选）
- [x] 前端实现（同步进度展示、HomeInfo/HomeHub 补齐、统一壁纸墙管理、平台图标、封面出血与 BGM 续播）
- [x] 全量编译、单测、发布与实机验证
