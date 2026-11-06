# 开发与验证

当前源码和持久边界见[架构](02-architecture.md)，启动及 API 见[运行指南](operations.md)，交付流程见 [Git 工作流](10-git-workflow.md)。当前源码组织、覆盖与实测见[阶段 23](23-domain-organization.md)，周期账单业务交付见[阶段 22](22-recurring-bills-delivery.md)，记账基础及整理成绩保留在[阶段 21](21-finance-delivery.md)和[阶段 20](20-repository-organization.md)。历史验收见[路线图](06-phase-one.md)链接的原报告。

MCP 当前工具/配置见 [mcp.md](mcp.md)。本轮账密登录、持久模拟端与手动冲突的合同见[认证与冲突](26-owner-access-sync-design.md)，真实客户端和验收证据见[本轮报告](27-owner-access-sync-delivery.md)；[阶段 24](24-mcp-delivery.md)保留原 MCP 交付事实。

正式模块名称为**日程、记账**，技术目录及测试前缀继续使用 `time`、`finance`。项目与子任务属于日程的既定未完成范围；现有基础能力或 MCP 测试通过只验证对应子范围，不能用作整个日程模块完成的证明。当前需求与状态见[产品范围](01-product-scope.md)，本次澄清见[记录](25-product-scope-clarification.md)。

## 正式验收

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

入口按顺序执行 fmt --check、全目标严格 Clippy --locked -D warnings、cargo test --locked 和正常构建。真实进程的配置、启动、重启、退出、迁移、健康及静态资源回归已归入 tests/device_sync/core/{startup,assets}.rs，由 cargo test 一次执行。入口成功后无需为同一状态再逐项重复这些命令。

有范围明确的变更时先运行相关场景：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked finance
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked bills
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync core::
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync time::calendar
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync time::todos::planning
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync mcp:: -- --nocapture
~~~

原命令的 calendar 名称筛选仍匹配各场景原测试名。tests/device_sync.rs 只登记模块；tests/device_sync/{core,time,finance}/ 按领域保存实际合同场景；tests/support/ 管理私有目录与模拟设备、受控进程、curl 请求、完整分页终端、SQL 快照、备份及显式旧 schema 夹具。测试支持不依赖生产内部私有模块，也不向生产添加故障或改时入口。

| 场景位置（tests/device_sync/） | 覆盖 |
|---|---|
| mcp/{lifecycle,time,finance,failures,recovery,journal,account}.rs | 官方 rmcp 真实 stdio、两版生命周期、53/22 工具及实际 outputSchema、账密 CLI 登录、四个冲突工具、完整候选、未知结果撤销/重登后原样恢复、原有业务与故障/基线合同 |
| core/identity_sync.rs | 模拟会话/撤销、record 门禁、幂等、分页/确认、竞争、SQL 回滚与新进程重放 |
| core/owner_access.rs | 真实 CLI 初始化/密码登录、Cookie/CSRF/同源、独立上下文、刷新/退出/失效、旧登录拒绝、持久限速/密码重置/撤销 |
| core/reconciliation.rs | 两个持久模拟端离线/在线独立增量、五类型/五记账 kind、同对象全手动候选、文本/删除竞争、决定重启与第三次修改、SQL 整体回滚、严格备份损坏拒绝 |
| core/backup/{baselines,wal,io,legacy}.rs | 恢复身份/完整基线、已提交 WAL、一致快照、文件发布、真实 I/O/锁失败、旧 schema |
| core/{startup,assets}.rs | 默认/显式配置、路径与退出、真实迁移；遍历全部 web 资源，验证内容/MIME/CSP/安全头/缓存和原生导入图 |
| time/todos/{lifecycle,inputs,concurrency,restart,recovery,wal,legacy}.rs | 待办权威、严格门禁、版本/幂等/删除、SQL 回滚、新进程、schema 4 与恢复 |
| time/todos/{deadlines,planning}.rs 及对应 *_recovery.rs | 截止/计划独立规则、UTC 纳秒/IANA/DST/限额、组合投影、旧版本与收据、WAL；原 10×8 keep-alive 回归在 deadlines.rs |
| time/events/、time/recurrence/ | 单次/重复的生命周期、时间边界、查询、门禁/限额、并发回滚、旧 schema/收据与恢复 |
| time/calendar/{queries,limits,series,restoration,legacy,recovery}.rs | 类别/关键词与有效实例、先过滤后限额、系列 seek 与例外、显式恢复竞争/回滚、schema 9/WAL/完整基线 |
| finance/{entries,queries,recovery}.rs | 八位金额、八币种、交易/调整/预算、引用/日期/日末溢出、筛选/完整汇总/读取基准、竞争/重放/回滚、旧 schema 与严格损坏拒绝 |
| finance/bills/{lifecycle,confirmation,concurrency,queries,gates,recovery}.rs | 月末/身份/下月编辑/生命周期、精确确认、版本/重放、三处回滚、长期待处理/分页、schema 11、WAL/跨页关联基线和损坏拒绝 |

各领域 fixtures.rs 只保存该领域的规范请求构造和特有断言，继续调用 tests/support。mod.rs 只声明与导入；一个完整合同场景不跨文件拆碎。当前测试名保持，模块前缀改变；按原场景名筛选仍可使用。阶段 23 对照原 109 个场景的实际主体，保留原规范 JSON、SQL 布局、收据和所有独立断言，只有资源合同按原生模块风险加强。

测试只创建私有临时数据库、模拟凭据和进程；curl 显式 --noproxy '*'，凭据从临时文件读入，不记录正文或认证头。停止前核对 PID、可执行文件及精确数据库路径，正常退出断言与失败清理共用支持模块。默认地址测试的 3000 端口须空闲；遇到占用先调查，不停止其他服务。10 轮 × 每轮 8 个认证 keep-alive 的退出/重启回归保留在 time/todos/deadlines.rs。

## 脚本用途审计

| 路径 | 调用关系与保留理由 |
|---|---|
| scripts/check-server.sh | 唯一完整验收入口；编排唯一质量门禁；进程及资源测试在 core/，继续复用 support |
| scripts/check-mcp-bridge.ps1 | Windows PowerShell 7.3+ stdio 桥接；私有 /tmp 自动登录状态夹具、不可达端口、无账本，验证 wsl.exe/22 个只读工具/stdout/退出；不替代 SDK 业务验收 |
| scripts/dev-env.sh | 所有 WSL 开发入口使用，仅向子进程补现有 PATH/代理默认值 |
| scripts/calendar-browser-fixture.sh | 正常二进制、模拟账号密码和私有库；浏览器/其他程序各自账密登录，完整自动化入口不调用；退出前核对可执行 inode 和精确 DB 路径 |
| scripts/performance-baseline.sh | 可选 release 构建/运行入口；必要时用现有 uv 准备临时 Python |
| scripts/performance-baseline.py | 上一入口的实际数据生成、HTTP/CLI/并发计时及清理；Python 标准库 |
| scripts/performance-query-plan.rs | Python 用 rustc 链接同版本 bundled SQLite，取得真实查询计划；非第二套性能入口 |
| scripts/performance-browser-probe.js | 仅供隔离页 DevTools，点击到完成状态后双 rAF；正式页面不引用，stop 后移除 |
| scripts/check-environment.sh | 独立工具链/代理/依赖下载诊断，使用临时 Cargo 缓存；不是应用验收重复项 |

已检查 Cargo、源码、脚本和文档引用。未发现无调用、无文档用途的孤立脚本。性能 Rust 辅助程序与浏览器探针测量对象不同，环境检查有意使用空缓存验证依赖下载，不并入日常验收，也不因日常无需运行而删除。

## 原生前端维护

web/time/、web/finance/ 是领域主目录，页面/样式和功能实现集中于各自目录。根目录两个 *.js 只启动 page.js；finance-snapshot.js 保留原 URL 的显式导出。没有新增包管理清单、前端构建系统或运行时依赖。修改内置资源后须正常 cargo build 并重启隔离夹具，再重新加载浏览器；当前服务不是从磁盘热读 web。

每页仅由 session.js 协调连接、未知结果、禁写和原请求重试；功能不得绕过 commit/sendPending 写业务或冲突决定。shared/access.js 管理 Cookie 登录和每页独立 IndexedDB/Web Locks，shared/conflicts.js 复用同一写协调器，shared/sync.js 先完整验证页面再应用/持久保存/ack。新增资源须登记内置路由；core/assets 遍历全部 web 文件与 import，验证 MIME、安全头及缓存。

## 浏览器与性能

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/calendar-browser-fixture.sh
~~~

在 http://127.0.0.1:3307/calendar 使用脚本输出的模拟账号密码登录。其他程序通过同一账号密码创建独立上下文，不能复用浏览器的 ID/游标。按变化范围验证业务、刷新/页面切换/退出、候选刷新恢复和人工决定、第三次修改、原请求未知结果、390 像素与键盘。夹具换新临时库时世代改变，先登录再明确重新接入，不清掉旧请求来绕过。结束核对可执行文件身份与精确临时 DB 后停止，自建脚本清理其目录。

同一夹具的 /finance 用于周期账单创建/编辑、未来/待处理/已处理、手动确认、关联交易编辑删除、跳过/结束/删除及双设备冲突。未知结果仅通过本临时页面 DevTools 的 Fetch 资源拦截模拟，完成后清除拦截及视口覆盖；不增加生产故障或改时入口。窄屏同时检查文档和对话框 scrollWidth，长交易 ID 须换行。

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/performance-baseline.sh
~~~

固定 release --locked；daily/large/near 三档模拟数据（包含 400/8000/18000 笔记账交易，部分分布于不同历史日期，以验证增量重放）；HTTP 包括 JSON 解码，页面绘制单独测量。默认暖查询 25 次，完整基线/全部摘要分页各 5 次，备份 create/check 各 3 次；P50/P95 最近秩，小样本不能证明吞吐上限。不清 OS 缓存，不设置脆弱 CI 时间阈值。可用 --profiles daily large 缩小复测；--serve-browser large 提供同数据的独立页面夹具。记账查询/写入、分类索引 seek、账户余额与严格备份也使用同一入口；记账币种/金额由运行时精确整数夹具生成，备份严格检查其全部收据。查询计划使用同一个 bundled SQLite，记账日期和端点必须走对应索引。新记账验收只使用临时数据，不执行 AccountingApp 的构建或测试。性能方法原始结果见[截止](17-todo-deadlines.md)、[计划](18-todo-planning.md)、[日历基础](19-calendar-completion.md)历史报告。

不为纯文档或路径整理机械重跑完整浏览器/性能矩阵。变更可能影响查询、展开、校验或渲染时，使用相同数据与方法比较。日志和截图只留本地忽略目录；正常进程、SQL/I/O 回归不构成断电或硬件故障证明。

MCP 自动化仍登记在 tests/device_sync.rs，复用原 Fixture/Server/HTTP/备份和进程核对。owner.rs 仅封装真实账号 CLI/HTTP，replica.rs 在原 support 上增加持久模拟端，分别保存远端、原共同基准、脏项/冻结操作与决定，不复制进程或账本框架。默认完整验收执行全部 MCP 场景。Windows 桥接可执行 `pwsh -File ./scripts/check-mcp-bridge.ps1`，不连接真实实例。性能只对实际变化的基线页验证/应用和新增历史/候选查询做必要检查，不机械扩展业务查询矩阵。

周期账单规模数据继续使用同一性能入口：daily/large/near 另含 16/250/900 个计划，各有 24 个处理事实（跳过/确认各半）。公元 1 年开始的长期欠期与 9999 年窗口直接定位；复合成功收据由运行时夹具生成并经正常严格备份校验。指标包含计划、待处理、已处理页、远期窗口/详情、完整已处理分页和“读取详情+手动确认”的两次 HTTP 总耗时。阶段 22 记录 daily/large 的实际数量、P50/P95 与候选检查数，未运行 near。
