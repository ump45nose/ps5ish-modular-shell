# 游戏资讯与 DLC：阶段 1 执行计划

- 工作区：`feat/game-news`，需求设计见 `.spec/stage-1.md`。
- 范围：shell-core 公告解析、清洗、6 小时磁盘缓存与 DLC 计数；shell-win 白名单图片缓存和 Steam 公告请求；Tauri `games_get_news`、安全媒体 URL 和 DLC 投影。
- 决定：两个工作包有接口依赖，按 W1.1 → W1.2 顺序执行；不增加第三方依赖；项目登记文件不存在，采用单个实现代理。设计侧已确认 delivery=merge，阶段 1 暂不合并，留在功能分支供阶段 2 完成后统一合并。
- 边界补充：设计侧批准迁移与扫描器构造点同步补齐 `GameFact.dlc_count: 0`，已同步更新阶段详细设计。
- 验收：C1.1–C1.6 的定向单测；C1.7 fmt、严格 clippy、workspace tests；启动一次应用并验证可执行的后端主路径，记录实测与尚未接入前端的边界。
- 进度：阶段 1 完成。W1.1（`4515bdc`）、W1.2（`0112973`）、审阅修正（`f1c69d6`）均已提交；独立审阅发现的普通方括号误删已修复并补回归断言。
- 验证结果：workspace fmt 与严格 clippy 通过；321 项测试通过，9 项原有硬件环境测试忽略。运行中正式 Console 持有全局单实例锁，设计侧决定将该项与新构建启动留给发布关口，未终止用户进程。
- 真实网络冒烟：隔离客户端经已有本地代理取得 Steam 730 的 10 篇官方公告、65 个块；Fresh/Stale 缓存及 3 张 PNG 下载/二次本地命中均通过。首次直连 12 秒超时；系统与真实应用配置保持不变。
- 已批准的必要联动：启用已有 quick-xml 的 HTML 实体 feature；GIF 媒体 MIME；命令生成清单与 main capability；已有扫描器、迁移、命令单测及集成测试的 DLC 构造点。
- 环境：P: 盘空间耗尽，保留原构建缓存，后续仅设置 `CARGO_TARGET_DIR=<build-dir>\ps5ish-game-news\target`；源码、SDL2 来源、数据及部署入口保持原路径。
- 运行证据：`.spec/runs/stage-1/`；阶段结论：`.spec/stage-1-summary.md`。
