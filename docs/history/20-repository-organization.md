# 日历交付后的仓库整理

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

日期：2026-10-26（Asia/Hong_Kong，UTC+08:00）。

## 基线与范围

现场 main、origin/main 和交接提交 911629cf03c38454cb5212f4d16d0aa7bcd570df 一致，工作区干净；fetch --prune、pull --ff-only 无新提交，建立 refactor/repository-organization。沿用 WSL Project 的 /root/Project、现有工具链和系统配置。

本轮整理测试、验收脚本、当前文档和时间领域的查询归属。服务端日历已交付；产品后续顺序维护在[产品范围](../01-product-scope.md)。没有新增业务行为或开展财务/参考项目研究。

## 实际合并与删减

| 原位置/重复部分 | 新位置与保留内容 | 删减依据 |
|---|---|---|
| tests/device_sync.rs 中共享支持与 8 个身份/record 场景混放 | 入口只登记模块；场景在 device_sync/identity_sync.rs；目录/进程/凭据在 support/process.rs | 共享支持与实际合同分开，不拆成多个 Cargo 测试二进制 |
| 六处相同的认证 HTTP 包装、四处相同的日历范围请求 | support/http.rs 的 call、calendar_range；原门禁专用 request_headers 等仍在 | 请求前置条件相同，删除包装克隆；不同门禁/错误断言保留 |
| todos.rs 的四类型模拟 Terminal，以及散落的备份、SQL 行收集、旧库准备 | support/{sync,backup,history,legacy}.rs | 其他领域不再依赖某一业务测试文件才能取得夹具；每个旧 schema 的列和 canonical 文本仍显式保留 |
| 19 处同样的新路径恢复准备，7 处快照/清单复制循环 | support/backup.rs 的 restore_fixture、copy_artifact_files | 只合并准备动作；新世代、双端基线、旧收据、损坏及原件不变断言继续由各场景持有；需检查目标路径的场景仍保留局部准备 |
| check-server.sh 中第二套启动/停止、HTTP、SQL 和目录清理实现 | device_sync/startup.rs 复用同一支持；脚本只编排质量门禁、测试和构建 | 唯一完整入口不再重复执行相同资源/健康检查，也不再依赖 sqlite3 CLI |
| Bash 资源校验和 + events.rs 的页面标记检查 | startup.rs 的原资源场景：/、/calendar、CSS、JS 逐字节匹配 web/，精确 Content-Type、CSP、no-store、nosniff、无凭据/外部运行时地址 | 一次真实 HTTP 请求同时证明资源与安全头；删除第二套 curl 和冗余标记断言 |

没有删除独立业务合同场景。58 单元 + 78 进程/HTTP 变为 58 + 81：新增三个 Rust 场景承接原脚本独有的默认/显式配置和重启、失败路径、schema-1 启动升级与失败回滚。测试名清单证明原 136 项全部仍在；除资源场景强化外，原测试体仅替换等价夹具准备/调用名。没有忽略或过滤失败测试。

check-server.sh 从 262 行减为 20 行；全部 scripts/ 从 975 行减为 733 行，tests/ 从 10295 行变为 10470 行，两者合计净减 67 行。此数字包含脚本场景迁入 Rust、原始响应/头统一捕获和停止前身份检查的新增支持；它只说明实际规模，不作为覆盖证据。

仓库八个正式脚本/辅助程序均有独立用途，未发现可直接删除的孤立文件。完整入口、其环境包装、独立浏览器、release 性能入口/数据生成、同版本 SQLite 查询计划、页面计时探针、独立环境诊断的调用关系和保留理由统一见[开发指南](../development.md#脚本用途审计)。没有增加框架、DSL 或转发脚本。

## 关键覆盖映射

| 风险 | 整理后独立断言位置（tests/device_sync/） |
|---|---|
| 认证/撤销 → 世代 → 协议 → 解析/缓存 | identity_sync.rs、todos/events/recurrence/deadlines/planning.rs、calendar_completion.rs 的原门禁矩阵 |
| 并发版本、同键同义/异义、成功与冲突新进程重放 | 各领域原并发及 normal/actual-new-process 场景；calendar_completion 的恢复竞争与精确收据 |
| 永久删除及旧键不能复活 | identity_sync、todos、events、recurrence、calendar_completion 原 tombstone/删除重试断言 |
| 真实 SQL 中途失败、状态/历史/收据/序号回滚、原键再试 | 各领域独立 trigger 失败场景，统一 SQL 快照仅替代重复行收集 |
| 旧 schema/持久操作/收据/备份 | backup_restore、todos 和各 *_recovery.rs；calendar_completion 的 schema-9 边界；support/legacy.rs 仅持有明确旧库准备 |
| WAL 一致性、损坏严格拒绝、新路径恢复、新世代与双端完整基线 | 原备份、各领域恢复及 calendar_completion 场景；19 处准备合并不合并后续断言 |
| DST/纳秒/重复稳定身份和例外恢复 | 原日期、重复、截止/计划单元与 HTTP 场景；calendar_completion 恢复场景 |
| 筛选先于限额、有效例外、整体超限与预算 | calendar_completion 原四类查询/限额场景及 recurrence/deadlines/planning 原边界 |
| 10 轮 × 每轮 8 个真实认证 keep-alive 的退出/重启 | deadlines.rs 原完整回归，测试体与次数保持 |
| 默认/显式启动、错误退出、路径、旧库迁移、健康/资源 | startup.rs；所有服务使用同一个受控进程支持 |

## 文档和源码入口

README 从 280 行缩为 33 行，只保留入口与导航。当前职责分别由[产品范围](../01-product-scope.md)、[架构](../02-architecture.md)、[运行/API/备份指南](../operations.md)、[开发与验证指南](../development.md)维护。运行/API 说明从 README 迁出，不另复制一套；迁移时修正自定义 3100 实例示例的健康 URL，使端口一致。

docs/06 只增加当前/历史分类说明，原阶段内容不改。阶段报告 08、09、11–19（含源码整理 15）保留原字节、事实和当时成绩；本地忽略的环境资料、交接包和用户文件保留。文档、脚本和 include_str! 相对引用均核查。

生产源码只把 events/{model,queries,rules}.rs 的只读 Range、类别、窗口校验与跨领域组合移至 modules/time/calendar.rs。events 保持单次事件权威及单项查询，原 /events HTTP 适配和认证事务调用新位置。组合主体除祖先模块路径外字节一致，SQL、排序、筛选与限额次序相同。没有按行数拆文件、加入空模块或扩展公共实体平台；web/calendar.js 无职责混改，本轮保留。

保持 schema 10、协议 6、备份格式 1；HTTP/CLI/配置/静态资源地址、序列化字段/顺序/枚举/可选值、canonical JSON、权威/版本/事务/幂等/统一流不变。31 个受保护文件与基线逐字节一致，包括 Cargo.toml/Cargo.lock、迁移 1–10、全部 web/、runtime.rs、全局收据聚合校验和上述文档。Intl 格式化复用、每次 render 的缓存、冲突保留输入、冻结原请求、全局禁写、恢复基线、独立端点解析与纳秒实现保持原样。

## 本轮实际验证

修改前完整入口开始于 2026-10-26 **21:52:20 +08:00**（13:52:20Z），退出 0：58 单元 + 78 真实进程/HTTP。

最终完整入口开始于 **22:18:55 +08:00**（14:18:55Z），退出 0：fmt --check、clippy --all-targets --locked -- -D warnings、58 单元 + 81 真实进程/HTTP、正常构建全部通过，0 failed/ignored/filtered。启动、重启、SIGINT 与资源现在由 cargo test 内的 startup 场景完成，没有在入口末尾重复执行。中途首次严格检查发现测试 Drop 的 unnecessary_unwrap，修正后重跑；没有业务修复。

真实浏览器使用正常 debug 二进制、原隔离夹具和 browser-A 模拟设备，实际创建单次定时事件、每日三次系列、同一待办计划+日期截止；核对月/周/议程、仅计划+关键词筛选、独立系列发现、原 position=0 的单次修改及显式恢复。系列版本 1→2→3，恢复后零例外、解除整组锁，原三实例和待办双投影可见。截图直接经工具核对；本地截图导出接口返回 EPERM，未生成或上传截图文件。页面实现未改，本轮未重演历史全部冲突/故障、390 像素/键盘及恢复双浏览器矩阵；相应自动化本轮完整运行。

### 同数据性能对照

组合查询搬迁前后分别运行原 performance-baseline.sh --profiles daily large，release --locked；暖查询各 25 次、长基线/摘要分页各 5 次、备份各 3 次，两种四路并发各 25 轮。两档来源/结果计数、并发后计数及查询计划一致。daily 为 64 事件/8 系列/240 待办/32 record/600 历史；large 为 1000/100/3000/500/7800；月结果分别 211/2846 项。

下表为 HTTP（含 JSON 解码），单位 ms、P50/P95；不包含浏览器绘制：

| 查询 | 修改前 | 修改后 |
|---|---:|---:|
| daily 月 | 1.546 / 2.325 | 1.754 / 2.343 |
| daily 周 | 0.888 / 1.447 | 0.978 / 1.549 |
| large 月 | 13.681 / 14.665 | 13.246 / 14.244 |
| large 周 | 4.440 / 5.378 | 4.553 / 5.510 |
| large 类别+命中关键词 | 12.699 / 13.976 | 13.013 / 14.969 |
| large 仅截止 | 3.836 / 4.579 | 3.723 / 5.543 |

没有把单次 P95 波动说成优化或证明绝无退化。查询主体、计划和计数保持，当前对照没有提供需要改动缓存/连接池/数据库的依据。未复测 near 或页面计时；两者的算法/页面和性能脚本本轮均未修改，没有新增 CI 时间阈值。

## 隔离、清理和交付

全部验收只使用 TempDir、模拟凭据、自建进程和独立备份/恢复；不读取或初始化用户真实库，不使用项目默认 data。浏览器停止前核对 PID 138330、正常二进制和精确私有数据库路径；SIGINT 退出 0，原 EXIT trap 删除夹具。独立检查本轮 /tmp/personal-hub-* 资源全部已清理，默认 data 不存在；页面退出连接、清除内存并关闭本轮标签。性能 helper/runtime/cache 自动清理，没有注入网络/视口覆盖。

仅本轮匿名验收/性能日志和审计摘要保留本地 logs/（忽略、不上传），临时编辑/审计脚本清理。没有工具链、全局 Git/SSH/代理/镜像/systemd/网络配置、AccountingApp 或 cloud-mail 变更。

按 docs/10 审核全部差异及每个 staged 文件，显式检查凭据、数据库、备份/恢复、日志、构建、缓存和环境材料，仅提交源码、必要脚本和正式文档。任务分支正常推送，验收后 main 整合并推送；独立远端 SHA、最终完整提交和工作区结果在交付消息报告，不强推或删除任务分支。

本轮必要整理与验证完成。正常进程与 SQL/I/O 测试不构成断电/硬件故障证明；其余产品边界见唯一产品范围入口。后续业务阶段另行开始。
