# 领域源码职责整理

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

日期：2026-10-29（Asia/Hong_Kong，UTC+08:00）。本轮完成源码、原生前端和集成测试的领域组织，业务合同继续由当前架构、时间规则及唯一 [finance.md](../finance.md) 维护。

## 现场与范围

接手为干净 main，HEAD 为 `804948b977f3039a9c405429fa6492055d1bd7fb`，origin 为既有私有仓库 `git@github.com:orionvoss/personal-hub.git`。fetch --prune origin、pull --ff-only 成功，无后续提交；新建 `refactor/domain-organization`，未复用或删除历史分支。

沿用 Windows 桌面 Codex → WSL Project `/root/Project`、现有工具链/代理/镜像/SSH。没有 Windows 工作副本、WSL Codex CLI、系统升级、全局配置改动、stash、reset 或强推。没有访问 AccountingApp、cloud-mail、真实账本、生产默认实例或用户真实备份/凭据。

保持单 Cargo package、schema 12、同步协议 8、备份格式 1 严格支持 schema 4–12；迁移 1–12、Cargo.toml/Cargo.lock、业务模型、金额规则和事务框架原样保留。

## 实际目录与旧新对应

| 原位置 | 当前归属和职责 |
|---|---|
| web/calendar.js 的页面闭包 | 根文件只启动 time/page.js；time/session.js 负责唯一生命周期/写入队列，calendar.js 负责范围/筛选/渲染，events.js、todos.js、series.js 各持有功能状态 |
| 日历时间格式化与重复摘要 | time/dates.js 负责原日期运算、ICU/单次 render 缓存和显示，recurrence.js 只负责规则摘要；原 UTC/本地输入映射仍归各表单 |
| web/finance.js 的密集页面闭包 | 根文件只启动 finance/page.js；session.js 负责唯一连接与冻结请求，editor.js 统一模态框身份/关闭/删除确认；accounts.js、transactions.js、budgets.js、bills/{plans,periods}.js 各持有自己的数据与操作 |
| 根 HTML/CSS | web/time/{index.html,calendar.css}、web/finance/{index.html,finance.css}；按领域集中，改善排版，CSS 声明保持；旧页面及 CSS URL 保留 |
| finance-snapshot.js 的全局函数 | finance/snapshot.js 的明确模块导出；原 URL 保留为重新导出入口；time/snapshot.js 独立校验待办 |
| 两页重复 DOM/错误绑定、基线快照循环 | shared/dom.js 与 shared/sync.js；后者是有限五类型适配，复用领域快照校验，没有通用实体注册或页面框架 |
| finance/queries.rs 中持久编解码 | finance/storage/codec.rs；精确整数持久 JSON 与 API 字符串的互转、完整历史快照编解码 |
| 同文件的 row/COLUMNS/SqlBook | finance/storage/book.rs；只作行解码与既有有限 Book 的 SQL 读取适配，使用调用者连接 |
| 同文件的账户、交易、月组合查询 | finance/queries/{accounts,transactions,summary,reference}.rs；transactions 保持唯一筛选/完整聚合实现，summary 复用它组合月预算 |
| finance/http.rs 页面函数、app 财务快照静态函数 | finance/page.rs 管理领域页面与模块资源；app 只合并路由，core/http 管理两个共享静态模块 |
| tests/device_sync/{identity_sync,startup,backup_restore}.rs | core/identity_sync.rs、core/startup.rs、core/assets.rs、core/backup/{baselines,wal,io,legacy}.rs |
| todos.rs 的 10 个完整场景 | time/todos/{lifecycle,inputs,concurrency,restart,recovery,wal,legacy}.rs；截止、计划及各旧版本恢复文件也集中在 todos/ |
| events.rs、recurrence.rs 及对应恢复 | time/events/、time/recurrence/，按生命周期、查询/日期、门禁/限额、并发、新进程和旧版本恢复归组 |
| calendar_completion.rs | time/calendar/{queries,limits,series,restoration,legacy,recovery}.rs |
| finance.rs、finance_queries/recovery.rs | finance/{entries,queries,recovery}.rs 与该领域 fixtures.rs |
| finance_bills.rs、finance_bills_recovery.rs | finance/bills/{lifecycle,confirmation,concurrency,queries,gates,recovery}.rs 与本领域规范请求夹具 |

完整源码导航见 [02-architecture.md](../02-architecture.md)，具体场景及命令见 [development.md](../development.md)。tests/device_sync.rs 和各 mod.rs 只登记模块、导入/导出；仍只有一个集成测试二进制。一个完整的恢复或竞争场景没有拆到多个文件。

## 状态、依赖与真实收敛

各页面通过工厂创建自己的会话和功能实例，功能状态在所属闭包内；跨功能只传明确接口。没有使用一组全局变量重新拼接旧文件。财务 editor 统一持有当前表单身份，功能提供操作与重新读取；两页各只有一个未确认请求槽和一个写入协调器。

网络、500 或响应丢失时，冻结原请求键、正文、版本、原会话及世代；重试仍走原协调器。全部 data-write 和各功能字段/分页由同一锁定状态组合，模态框内重试按钮继续可用。冲突只解除已确认失败请求，保留表单并提供明确读取最新版本。连接/加载/编辑票据、AbortController、关闭/范围切换检查保留；财务旧连接失败及异步清理只影响原会话，不能清除或解锁替换会话。pagehide 和退出清除页面内存。

共用的快照循环应用 record/todo/event/series/finance 和五种财务 kind 的完整快照，不在中间页假设交易与账期已经齐全。全部页应用并确认之前仍禁写。两个页面保留真实差异：日历重新发现设备状态并从确认游标续读、结束后核对服务基线；财务从零重建内存基线。API 错误呈现、页面刷新和锁定细节各自维护，没有强行统一为万能框架。

共享 DOM/事件错误绑定、基线快照循环和精确财务校验收敛为单份；日历规则摘要、时间显示支持各有明确归属。格式化器仍复用，每次 render 清空展示缓存，不缓存权威或查询。账户端点清单由账户功能提供给交易、调整和账期；账期确认复用交易表单及操作数据，不复制第二份实际交易规则。

后端 commands、queries 和 validation 现在直接依赖存储编解码/Book，写命令不再通过业务查询文件取得持久化能力。原 queries.rs 的 **23 个函数主体**在排除空白、解析源路径后逐个一致，SQL、过滤/排序/分页次序、完整汇总、精确金额序列化及显式超限保持。没有在拆分点新增连接或事务；认证、确认双权威、分录/关联、历史/收据和连续序号的原子边界保持。

finance/rules.rs 保留同一纯状态转换及其有限 Book 接口；validation.rs 保留按全局时序的重放和投影/收据核对，只调整存储引用。bills 后端已有 model/schedule/rules/queries/http 边界，维持原结构。性能脚本保持既有实现，只修改完整验收脚本的一行当前测试路径注释。没有为文件长度建立空目录或新的 utils/common 大文件。

## 自动化与覆盖证据

修改前完整验收：**13:20:57–13:21:05 +08:00**，退出 0，66 单元 + 109 真实进程/HTTP，0 failed/ignored/filtered。

最终完整验收：**14:03:20–14:03:30 +08:00**（06:03:20–06:03:30Z），退出 **0**。唯一入口包括 fmt --check、全目标 Clippy --locked -D warnings、66 单元 + 109 真实进程/HTTP、正常构建；没有过滤或忽略失败场景。

实际执行入口：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync calendar_local_page_assets -- --nocapture
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/performance-baseline.sh --profiles daily large --samples 25
wsl.exe -d Project -- /root/Project/scripts/calendar-browser-fixture.sh
~~~

不是只比较数量：逐一映射原 109 个测试函数，缺失 0、新增 0；保留字符串、原始/规范 JSON、SQL 和收据文本，归一空白及 include 路径后，**108 个场景主体一致**。原资源场景升级为递归检查全部 web 文件、原 URL 别名和每个静态 import 的服务可达性，逐项核对字节、MIME、CSP、no-store、nosniff、no-referrer、无外部运行时资源及无凭据嵌入；缺失模块仍 404。原 66 单元场景未删除或改名。

| 保留的独立合同 | 当前场景位置（tests/device_sync/） |
|---|---|
| 认证/撤销→世代→协议→解析/基线→幂等/版本 | core/identity_sync；time 各权威 inputs/gates；finance/recovery、bills/gates |
| 同键同义/异义、双端竞争、永久删除、新进程成功/冲突/无变更重放 | 各领域 concurrency/restart；finance/{entries,recovery}、bills/{concurrency,lifecycle} |
| 真正 SQL 中途失败、全部权威/投影/收据/序号回滚 | todos/events/recurrence/calendar 的 concurrency/restoration；finance/recovery 与 bills/recovery 三处注入 |
| schema 4–12、旧请求/收据字节、严格损坏拒绝 | core/backup/legacy、各领域 legacy/*_recovery/recovery；生产迁移与备份单元原场景 |
| 已提交 WAL、一致备份、新世代/撤销/完整基线 | core/backup/{wal,baselines}、时间恢复、finance/bills/recovery 和 finance/recovery |
| UTC 纳秒、IANA/DST、全天半开边界、重复稳定身份、有效例外 | 原时间单元；time/events/queries、recurrence/dates、todos 的截止/计划、calendar/restoration |
| 查询先过滤后限额、完整汇总/分页/明确超限 | time/calendar/{queries,limits}、finance/queries、bills/queries |
| 默认/显式启动、迁移失败、正常重启、10×8 keep-alive 退出 | core/startup、time/todos/deadlines |
| 所有原生模块、MIME/CSP/安全头、旧资源 URL | core/assets |

领域 fixtures.rs 只持有领域规范请求或 SQL/断言知识；所有进程、HTTP、模拟终端、SQL 收集、备份/旧库基础设施继续复用原 tests/support，未复制第二套框架。

## 真实浏览器

在正常 debug 二进制、原 calendar-browser-fixture.sh 私有库与 A/B 模拟设备上执行；随后用正式 backup create/check/restore 生成独立私有恢复副本，加载最终模块并验证恢复。浏览器期间实际完成：

- 单次定时事件、每日三次系列、全天事件、同一待办的计划与日期截止；月/周/议程及范围关键词组合。
- 重复单次修改，系列管理显示完整原/当前时间；明确恢复 position=0，系列版本 2→3，例外 1→0、解锁整组规则。
- 日历双端版本冲突保留 A 标题，显示读取最新版本入口，明确读到 B 标题。财务账户设置冲突保留 `-1.00000001` 目标余额，重新读取后正常调整。
- 多币种 `100.00000001`/`10.00000001` 开账，`0.00400001` 普通支出、精确备注/金额组合筛选、月预算及派生余额；详情继续读到原精度。
- 周期确认连续模拟 500、断网、提交返回 200 后丢失响应；三次正文（含键/版本）相同，模态框内原请求重试，所有功能写入/字段持续禁用，最终只有一笔交易与一个处理事实。
- 最终日历资源同样重演三次故障，正文相同，模态框原请求重试后仅一个全天事件；对照全页 data-write 与表单冻结。
- 周期下月规则编辑、不可撤销跳过、结束、永久删除；旧处理事实保留原 `0.00000001`，下月默认值为 `0.00000002`。关联交易从 `0.00800001` 编辑为 `0.00900001`，Enter 确认删除后账期为“已确认／交易已删除”，不重开。
- 未来期无保存入口；账期读取下一页从 2028-12 继续，保留分页基准。财务恢复通过仅限本页的 DevTools 拦截将每页调整为 1 个快照，实际应用/确认 **17 页**；交易与账期分开，过程中持续禁写，包含五类型/五财务 kind，最终完成才开放。
- 已有事件两端、待办计划两端和截止均由正式 API 合成纳秒值；页面改 UTC 编辑元数据并改标题，拦截实际提交核对全部原 UTC 纳秒字符串不变。
- 账户旧读取被暂停后退出/重连，未重新打开旧表单；切换单次→整组的读取返回前关闭事件窗口，迟到返回未重开窗口。
- 实际 **390×844**：两页 document clientWidth=scrollWidth=375；财务未来期对话框 320=320、事件 349=349、待办 365=365、系列 349=349。标题/输入聚焦、金额 Tab→分类、事件标题 Tab→类型、Escape 关闭、Enter 两步删除均实际操作。

验收中修正了本轮拆分引入的系列时间参数遮蔽、事件模态框重试绑定遗漏、待办筛选重复绑定，并在最终内置资源重验。没有带着已知失败收尾。通用 viewport 覆盖首次没有影响已有页，实测识别仍为 1280×720 后改用本页 DevTools 设置，最终以上尺寸为实际 DOM 读数。

浏览器拦截、两页设备视口和浏览器视口覆盖全部清除；退出内存连接并关闭本轮标签。HTML/CSS 最后归入领域目录后，在最终完整验收构建上重新启动独立夹具，实际连接两页并打开事件/账户表单，两页脚本错误均为 0；退出并关闭该冒烟标签。窄屏截图及匿名原请求摘要仅留聊天本地/忽略 logs，不提交。没有增加生产改时或故障入口。

## 同数据性能对照

整理前 **13:22:57**、整理后 **13:45:29 +08:00** 开始的既有 release --locked 基线，daily/large 各暖查询 25 次，完整分页 5 次、备份 create/check 各 3 次，并发矩阵仍由同一脚本执行。没有另建性能框架。

两次的 counts_before、counts_after、result_counts 和所有 query_plans 逐项一致。daily 为 64 事件/8 系列/240 待办/32 record，加 400 普通财务交易、16 计划/384 处理事实；large 为 1000/100/3000/500，加 8000 普通交易、250 计划/6000 处理事实。初始全局历史 1594/25052；包含多快照确认与历史账本。日期/端点/分类/账期索引和严格重放计划保持。

单位 ms，P50 / P95；HTTP 含 JSON 解码：

| 操作 | daily 前 | daily 后 | large 前 | large 后 |
|---|---:|---:|---:|---:|
| 月日历 | 1.432 / 2.091 | 1.513 / 1.814 | 13.004 / 14.171 | 13.138 / 14.145 |
| 全部交易与完整每日合计 | 2.608 / 3.473 | 2.553 / 2.791 | 37.906 / 39.026 | 38.773 / 40.317 |
| 财务月汇总/预算 | 1.555 / 1.736 | 1.512 / 1.793 | 18.236 / 19.139 | 18.540 / 20.293 |
| 财务组合筛选 | 1.171 / 1.864 | 1.155 / 1.289 | 10.372 / 11.218 | 10.274 / 10.982 |
| 账户精确余额 | 0.692 / 0.910 | 0.699 / 1.235 | 3.850 / 4.282 | 3.806 / 4.024 |
| 全部逾期待处理页 | 10.475 / 11.208 | 10.578 / 11.404 | 161.675 / 165.221 | 164.697 / 172.024 |
| 已处理账期页 | 1.798 / 2.009 | 1.737 / 2.030 | 1.980 / 2.217 | 1.943 / 2.943 |

没有把时延波动说成性能优化或证明没有任何退化；本轮 SQL/聚合主体、计数和查询计划保持，未提供需要修改缓存/连接池的依据。未运行 near。该表不包含浏览器绘制计时：页面保留原渲染/格式化算法，实际复验交互和模块加载，不为等价搬迁机械重跑旧渲染规模矩阵。HTML/CSS 最后的领域路径调整与注释更新不改变这些后端测量对象。

## 隔离、文档与交付

所有库、凭据、备份和恢复内容均为本轮自建合成夹具；性能脚本的临时 Python/runtime/cache 按原入口清理。浏览器正常退出前核对 `/root/Project/target/debug/personal-hub` 及精确临时数据库路径；进程退出 0 后确认路径位于本轮命名的 /tmp 目录、不是符号链接且没有使用进程，再清理自建目录。默认 data 未创建。

README、当前架构、开发/运行指南及阶段导航更新，完整业务合同继续集中维护。历史报告 08、09、11–22 未改写。一次性迁移/静态作用域/覆盖审计、固定版本格式化工具、原始日志和截图均为本地制品，没有成为项目依赖、运行时资源或正式验收的额外前提。

交付前审阅全部新增文件和完整差异，执行 git diff --cached --check；显式逐类核对数据库/WAL/SHM、备份/恢复、凭据/敏感配置、日志、构建输出、工具链/缓存、APK、环境材料及原始交接包，不能只依赖忽略规则。仅必要源码、测试、脚本注释及正式文档纳入提交。任务分支正常提交/推送，验收后按个人流程快进 main 并同步；最终 SHA 及独立远端核对在交付消息报告，保留任务分支。

本轮未发现阻塞交付的遗留错误。既有查询规模上限、周期账单活计划线性成本、仅在线页面和当前业务暂缓项保持原边界；正常进程/SQL/I/O 测试不替代断电或硬件故障证明。
