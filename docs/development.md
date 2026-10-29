# 开发与验证

当前源码和持久边界见[架构](02-architecture.md)，启动及 API 见[运行指南](operations.md)，交付流程见 [Git 工作流](10-git-workflow.md)。最近周期账单实测见[阶段 22](22-recurring-bills-delivery.md)，财务基础及整理成绩保留在[阶段 21](21-finance-delivery.md)和[阶段 20](20-repository-organization.md)。历史验收见[路线图](06-phase-one.md)链接的原报告。

## 正式验收

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

入口按顺序执行 fmt --check、全目标严格 Clippy --locked -D warnings、cargo test --locked 和正常构建。真实进程的配置、启动、重启、退出、迁移、健康及静态资源回归已归入 tests/device_sync/startup.rs，由 cargo test 一次执行。入口成功后无需为同一状态再逐项重复这些命令。

有范围明确的变更时先运行相关场景：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked finance
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked bills
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync startup
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync calendar_completion
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync planning
~~~

原命令的 calendar 名称筛选仍匹配各场景原测试名。tests/device_sync.rs 只登记模块；tests/device_sync/ 保存实际合同场景；tests/support/ 管理私有目录与模拟设备、受控进程、curl 请求、完整分页终端、SQL 快照、备份及显式旧 schema 夹具。测试支持不依赖生产内部私有模块，也不向生产添加故障或改时入口。

| 场景位置（tests/device_sync/） | 覆盖 |
|---|---|
| identity_sync.rs | 本机授权/撤销、record 门禁、幂等、分页/确认、并发、真实 SQL 回滚与进程重放 |
| backup_restore.rs | WAL 一致性、恢复身份/基线、文件发布及真实 I/O/锁失败 |
| todos.rs、events.rs、recurrence.rs、deadlines.rs、planning.rs | 各自权威、时间、版本、请求键、范围和资源合同 |
| *_recovery.rs | 对应旧 schema/操作/收据、严格损坏拒绝、迁移及恢复；版本专属 SQL 不合并 |
| calendar_completion.rs | 类别/关键词先过滤后限额、有效例外、系列发现、显式恢复、竞争/回滚及旧格式 |
| finance.rs、finance_queries.rs、finance_recovery.rs | 八位金额/边界、八币种、四类交易/预算、编辑删除、日期/日末溢出、筛选/完整每日合计/分页、双端竞争/重放、SQL 回滚、schema 10 恢复、WAL 和重算摘要后的损坏拒绝 |
| finance_bills.rs、finance_bills_recovery.rs | 月末/起止/身份、长期待处理、下月编辑、生命周期、精确确认、并发/重放、三处 SQL 回滚、真实 schema 11、WAL/跨页基线和账单损坏拒绝 |
| startup.rs | 默认/显式配置、路径、错误退出、真实迁移、资源逐字节匹配与安全响应头 |

测试只创建私有临时数据库、模拟凭据和进程；curl 显式 --noproxy '*'，凭据从临时文件读入，不记录正文或认证头。停止前核对 PID、可执行文件及精确数据库路径，正常退出断言与失败清理共用支持模块。默认地址测试的 3000 端口须空闲；遇到占用先调查，不停止其他服务。10 轮 × 每轮 8 个认证 keep-alive 的退出/重启回归保留在 deadlines.rs。

## 脚本用途审计

| 路径 | 调用关系与保留理由 |
|---|---|
| scripts/check-server.sh | 唯一完整验收入口；删除原重复 Bash 启动、停止、HTTP、SQL 夹具及重复资源检查 |
| scripts/dev-env.sh | 所有 WSL 开发入口使用，仅向子进程补现有 PATH/代理默认值 |
| scripts/calendar-browser-fixture.sh | 独立真实浏览器夹具，正常二进制、双模拟设备、私有库；完整自动化入口不调用 |
| scripts/performance-baseline.sh | 可选 release 构建/运行入口；必要时用现有 uv 准备临时 Python |
| scripts/performance-baseline.py | 上一入口的实际数据生成、HTTP/CLI/并发计时及清理；Python 标准库 |
| scripts/performance-query-plan.rs | Python 用 rustc 链接同版本 bundled SQLite，取得真实查询计划；非第二套性能入口 |
| scripts/performance-browser-probe.js | 仅供隔离页 DevTools，点击到完成状态后双 rAF；正式页面不引用，stop 后移除 |
| scripts/check-environment.sh | 独立工具链/代理/依赖下载诊断，使用临时 Cargo 缓存；不是应用验收重复项 |

已检查 Cargo、源码、脚本和文档引用。未发现无调用、无文档用途的孤立脚本。性能 Rust 辅助程序与浏览器探针测量对象不同，环境检查有意使用空缓存验证依赖下载，不并入日常验收，也不因日常无需运行而删除。

## 浏览器与性能

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/calendar-browser-fixture.sh
~~~

按输出目录在 http://127.0.0.1:3307/calendar 选择 A.header。另一模拟端可使用该夹具的 B.header 验证竞争。按变更范围验证单次/重复事件、待办计划和截止、类别/关键词、系列与例外恢复；页面逻辑变化时再检查冲突保留输入、冻结请求重试、390 像素与键盘。结束先退出连接并关闭本轮标签，再核对并停止自建进程，原夹具清理私有目录。

同一夹具的 /finance 用于周期账单创建/编辑、未来/待处理/已处理、手动确认、关联交易编辑删除、跳过/结束/删除及双设备冲突。未知结果仅通过本临时页面 DevTools 的 Fetch 资源拦截模拟，完成后清除拦截及视口覆盖；不增加生产故障或改时入口。窄屏同时检查文档和对话框 scrollWidth，长交易 ID 须换行。

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/performance-baseline.sh
~~~

固定 release --locked；daily/large/near 三档模拟数据（包含 400/8000/18000 笔财务交易，部分分布于不同历史日期，以验证增量重放）；HTTP 包括 JSON 解码，页面绘制单独测量。默认暖查询 25 次，完整基线/全部摘要分页各 5 次，备份 create/check 各 3 次；P50/P95 最近秩，小样本不能证明吞吐上限。不清 OS 缓存，不设置脆弱 CI 时间阈值。可用 --profiles daily large 缩小复测；--serve-browser large 提供同数据的独立页面夹具。财务查询/写入、分类索引 seek、账户余额与严格备份也使用同一入口；财务币种/金额由运行时精确整数夹具生成，备份严格检查其全部收据。查询计划使用同一个 bundled SQLite，财务日期和端点必须走对应索引。新财务验收只使用临时数据，不执行 AccountingApp 的构建或测试。性能方法原始结果见[截止](17-todo-deadlines.md)、[计划](18-todo-planning.md)、[日历完成](19-calendar-completion.md)历史报告。

不为纯文档或路径整理机械重跑完整浏览器/性能矩阵。变更可能影响查询、展开、校验或渲染时，使用相同数据与方法比较。日志和截图只留本地忽略目录；正常进程、SQL/I/O 回归不构成断电或硬件故障证明。

周期账单规模数据继续使用同一性能入口：daily/large/near 另含 16/250/900 个计划，各有 24 个处理事实（跳过/确认各半）。公元 1 年开始的长期欠期与 9999 年窗口直接定位；复合成功收据由运行时夹具生成并经正常严格备份校验。指标包含计划、待处理、已处理页、远期窗口/详情、完整已处理分页和“读取详情+手动确认”的两次 HTTP 总耗时。阶段 22 记录 daily/large 的实际数量、P50/P95 与候选检查数，未运行 near。
