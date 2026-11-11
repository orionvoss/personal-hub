# 开发与验证

当前源码和持久边界见[架构](02-architecture.md)，启动及 API 见[运行指南](operations.md)，交付流程见[Git 工作流](10-git-workflow.md)。认证、同步和 MCP 合同分别维护在[认证与冲突](26-owner-access-sync-design.md)和[MCP 使用](mcp.md)。回归和真实客户端实测见[访问密钥与本机试用](history/29-access-key-preview.md)，历史验收见[路线索引](06-phase-one.md)。

当前 schema 23、全量同步协议 15、模块同步合同 2、邮件规则 3、备份格式 1；MCP 共 87 个工具，只读配置发现 37 个。五模块的云服务器＋网页范围已交付，后续职责整理和缺陷修复分别记录验收范围。开发只使用隔离协议对端、临时库、模拟身份和自建内容，不连接真实邮箱；较早版本的历史成绩不代替当前功能证据。

各阶段的必要检查与浏览器证据统一见[交付清单](30-web-product-progress.md)，邮件、资料和搜索的细节分别见对应当前合同。整体验收不重复各阶段浏览器场景；只修复实际失败并按影响范围复验。源码运行保持 Rust，浏览器使用原生 JavaScript，无前端构建进程。

资源优化的测量口径与边界单独维护在[性能与资源](performance.md)。SQL 步数、线程数与写入次数用于定位工作量，不能当作目标硬件上的整站加速倍数。

正式模块名称为**日程、记账、资料、邮件、密码库**，技术目录及测试前缀继续使用 `time`、`finance`。项目／时期与子任务已交付，属于日程的既定内置范围；现有基础能力或 MCP 测试通过只验证对应子范围，不能用作整个日程模块完成的证明。当前需求与状态见[产品范围](01-product-scope.md)，本次澄清见[记录](25-product-scope-clarification.md)。

## 正式验收

2026-11-11 晚间服务端审计修复邮件游标／状态／网络截止时间、重复待办筛选、上传预认证与 SIGTERM 停机，并减少身份 SQL 编译和重复备份验证。实现、失效样本及最终验证见[服务端审计记录](36-server-performance-stability.md)。下文邮件阶段成绩保留为该阶段历史，不替代本轮验收。

当前最终门禁从 `2026-11-11T13:28:32Z` 开始，`scripts/check-server.sh` 完整通过 Shell 语法、fmt、全目标严格 Clippy、110 项单元（16.89 秒）、185 项集成／进程（15.21 秒）及正常构建。6 项手动夹具按设计忽略；日志为本地 `target/server-audit/server-check-final.log`。其中包括新补的停机传输收尾、半包无落库和原回执跨重启重放。

构建注意：当前锁定的 `imap-proto 0.10.2` 在 Rust 1.99.1 下编译与测试通过，但 Cargo 会提示其代码将在未来 Rust 版本不兼容。该预警不是本次失败；后续升级工具链时须复核上游修复或替代版本。

2026-11-11T12:57:30Z 开始的最终 `scripts/check-server.sh` 已完整通过：Shell 语法、fmt、全目标严格 Clippy、103 项单元（27.08 秒）、177 项集成／进程（31.50 秒）及正常构建；独立 Android 恢复夹具 1 项、device_sync 手动／Mox／资源夹具 5 项按设计忽略。正式日志为本地 `target/mail-providers/check-server-final.log`。本次包括新增 multipart 依赖与发送路径、schema 23 的历史观察／旧规则回执边界及 Hosted 开户绑定校验。新增 3 项备份回归先复现缺陷，再验证修复；现有 scope 回归也加入开户 actor 检查。

最新 multipart Hosted 综合另行实际运行并通过（19.48 秒），日志为 `target/mail-hosted/hub-acceptance-final.log`：实际 SMTP 入站与附件、回复／回复全部／转发及 To/Cc/Bcc、同队列 ID 的临时失败续投与永久失败、严格备份／恢复均已覆盖。`--resume` 的嵌套路径、配置符号链接、proc 符号链接和错误标记 4 项负向检查均在执行前拒绝；原隔离 runtime 正常续启并通过上述综合。自有 Mox 与回环 SMTP 对端随后正常退出，测试监听关闭。

此前 2026-11-11T12:41:52Z 开始的首轮 `scripts/check-server.sh` 已从头完整通过：Shell 语法、fmt、全目标严格 Clippy、100 项单元、177 项集成／进程及正常构建；另有独立 Android 恢复夹具 1 项、device_sync 手动／Mox／资源夹具 5 项按设计忽略。正式日志为本地 `target/mail-providers/check-server.log`。前次资源测试的编译／格式问题，以及旧 scope SQL 夹具漏写 rule_version、密码库助手仍用协议 14 的问题均已修正；失败日志保留且不计作通过。真实 Hosted 综合回归另行通过 `target/mail-hosted/hub-acceptance.log`，不以默认忽略代替实际运行。资源测量与真实账号／生产接入仍以阶段清单各自证据为准。


当前 Gmail／Graph／Hosted 阶段的完整验收单独记录在[邮件阶段清单](35-mail-next-stage.md)。定向 `cargo test --locked mail_ -- --nocapture` 已通过 11 项单元和 11 项集成场景，2 项手动夹具忽略；覆盖 Gmail 全量/history 分页、多标签、实际 MIME/附件、草稿身份、未知发送，Graph delta 失效、回复/转发和授权恢复，以及迁移 22→23 的原授权/旧规则回执字节保留与失败回滚。同步读取中途 401 重新刷新后仅重读一次；刷新失败不推进游标。严格全目标 Clippy 已通过。这些定向结果不代表真实 OAuth、生产 SMTP 或整套资源验收完成。

后续模块客户端同步升级至 schema 22，保留全量协议14并新增模块合同1。完整运行及失败场景精确复验最终覆盖 96 项单元、174 项集成／进程全部通过；22 个旧测试仅修正当前升级目标21→22，未重跑其余已通过场景。Shell、fmt、严格 Clippy、正常构建通过；具体过程与分次计数见[模块同步交付](33-module-client-sync.md)。新增 `core/module_sync/` 和持久 `support/module_replica.rs` 验证各 App 独立落盘、模块分页、范围及恢复，`core/backup/client_scopes.rs` 与 `backup/validation/clients/` 验证严格迁移／备份。

2026-11-11 单人日常打磨完整检查通过 91 项单元、161 项进程／HTTP 测试（2 项手动夹具忽略）及全部质量门禁。后续窄屏排版与状态文字仅复验受影响静态资源场景、实际浏览器、fmt 和差异检查。具体操作、故障注入、截图及清理证据见[本轮交付](32-solo-daily-polish.md)，没有将较早成绩重复计为新验证。

用户随后明确五模块分别对应五个 Android App；[客户端接入](native-clients.md)维护真实支持与全局同步限制。邮件程序会话授权补充由 `mail/http/program_authorization.rs` 的 3 项新场景及原 Graph／Cloud／owner 3 项场景定向验证，不重复全部业务测试，也不把原生 HTTP 验证写成 Android App 已交付。

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

入口按顺序执行安装脚本 Shell 语法检查、fmt --check、全目标严格 Clippy --locked -D warnings、cargo test --locked 和正常构建。真实进程的配置、启动、重启、退出、迁移、健康及静态资源回归已归入 tests/device_sync/core/{startup,assets}.rs；全新安装、备份恢复与升级在 core/install.rs，由 cargo test 一次执行。入口成功后无需为同一状态再逐项重复这些命令。

当前完整验收使用 Rust 测试、fmt、严格 Clippy、构建及轻量 Shell 语法检查，不依赖 Python 或 Node。Rust 资源场景核对全部静态文件、同源安全响应头和原生模块引用图；新增网页行为在真实浏览器验证，包括离线、密码学和手动冲突边界。此前 `check-web.mjs` 等辅助检查保留已有断言与阶段证据，不作为当前安装或验收依赖。网页无需前端构建服务；离线边界见[网页本地草稿](web-offline.md)。

有范围明确的变更时先运行相关场景：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked finance
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked bills
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync core::
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync time::calendar
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync time::todos::planning
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync mcp:: -- --nocapture
~~~

tests/device_sync.rs 只登记模块；tests/device_sync/{time,finance,material,mail,vault}/ 与五个业务领域对应，core/ 只放公共能力，mcp/ 放适配集成。重复待办在 time/todo_series/。tests/support/ 管理私有目录与模拟设备、受控进程、curl 请求、完整分页终端、SQL 快照、备份及显式旧 schema 夹具。测试支持不依赖生产内部私有模块，也不向生产添加故障或改时入口。

| 场景位置（tests/device_sync/） | 覆盖 |
|---|---|
| mcp/{lifecycle,time,finance,failures,recovery,journal,account,https}.rs | 官方 rmcp 真实 stdio、两版生命周期、当前工具发现及实际 outputSchema、首次登录互斥、旧配置拒绝与有效新身份无法套用旧日志、四个冲突工具、未知结果撤销及重登恢复、原业务与故障/基线、真实 TLS 登录及写入、证书和主机名失败 |
| core/identity_sync.rs | 模拟会话/撤销、record 门禁、幂等、分页/确认、竞争、SQL 回滚与新进程重放 |
| material/http.rs | 三类资料CRUD、实际文件、组合搜索、版本冲突、schema19升级及历史文件备份／损坏拒绝 |
| core/install.rs | 私有前缀全新安装、初始化／启动／登录、实际备份恢复、停机升级与配置密钥保留 |
| core/search.rs、mcp/material.rs | 六类原权威只读搜索／引用；资料真实 SDK 输出 Schema、长正文、手动候选与收据 |
| core/owner_access.rs | 真实 CLI 生成密钥、Cookie/CSRF/同源、独立上下文、退出/到期、持久限速/轮换/撤销、schema 13 转换及原收据、严格旧备份与恢复 |
| core/reconciliation.rs | 两个持久模拟端离线和在线独立增量、五类型/五记账 kind、同对象手动候选、文本及删除竞争、决定重启与第三次修改、SQL 整体回滚、备份中的候选及决定损坏拒绝 |
| core/backup/{baselines,wal,io,legacy}.rs | 恢复身份/完整基线、已提交 WAL、一致快照、文件发布、真实 I/O/锁失败、旧 schema |
| core/{startup,assets}.rs | 默认/显式配置、路径与退出、真实迁移；遍历全部 web 资源，验证内容/MIME/CSP/安全头/缓存和原生导入图 |
| mail/http.rs、mcp/mail.rs | 两项正式提供方综合 HTTP 场景及一项官方 SDK 场景已通过必要隔离验收，范围见下文 |
| vault/{http,backup}.rs | 密文头/条目、主密码重包和密文备份恢复；仅模拟秘密 |
| time/projects.rs | 日期组合、归属唯一与多关联、循环、移动／删除／完成、schema 14 旧任务迁移、跨页同步、手动冲突、SQL 回滚和严格备份恢复；MCP 代表场景在 mcp/time.rs |
| time/todos/{lifecycle,inputs,concurrency,restart,recovery,wal,legacy}.rs | 待办权威、严格门禁、版本/幂等/删除、SQL 回滚、新进程、schema 4 与恢复 |
| time/todos/{deadlines,planning}.rs 及同名子目录 | 入口只放共享夹具和场景声明；生命周期、查询、输入、并发、recovery/分别组织；原10×8 keep-alive回归在deadlines/concurrency.rs |
| time/events/、time/recurrence/ | 单次/重复的生命周期、时间边界、查询、门禁/限额、并发回滚、旧 schema/收据与恢复 |
| time/calendar/{queries,limits,series,restoration,legacy,recovery}.rs | 类别/关键词与有效实例、先过滤后限额、系列 seek 与例外、显式恢复竞争/回滚、schema 9/WAL/完整基线 |
| finance/{entries,queries,recovery}.rs | 八位金额、八币种、交易/调整/预算、引用/日期/日末溢出、筛选/完整汇总/读取基准、竞争/重放/回滚、旧 schema 与严格损坏拒绝 |
| finance/bills/{lifecycle,confirmation,concurrency,queries,gates,recovery}.rs | 月末/身份/下月编辑/生命周期、精确确认、版本/重放、三处回滚、长期待处理/分页、schema 11、WAL/跨页关联基线和损坏拒绝 |

各领域 fixtures.rs 保存该领域的规范请求和特有断言，继续调用 tests/support。mod.rs 负责模块声明与导入。原场景名可继续用于筛选。阶段 23 的模块迁移与当时覆盖映射见[领域整理报告](history/23-domain-organization.md)。

2026-11-11 前两批文件职责整理保持当时的 schema 20／同步协议 14、HTTP、MCP 工具与所有测试断言。较长测试文件按独立行为分组，函数名不变，完整 Rust 测试路径因新增子模块而改变；按函数名或领域前缀筛选即可。日程 HTML/CSS 的 source 片段通过 Rust 编译期拼接，assets 场景验证拼接后的完整响应、缓存清单和全部原生 JS 导入，片段不新增请求。现有历史报告保留旧路径，当前导航以[架构与文件组织](02-architecture.md)为准。

第二批继续保留原入口：记账从 `rules.rs` 进入 `rules/{shape,normalize,book,apply}.rs`，从 `validation.rs` 进入 `validation/{replay,receipts,projections}.rs`；日程从各自 `queries.rs` 进入 `todos/queries/{row,list,calendar}.rs` 或 `recurrence/queries/{series,instance,window}.rs`。搜索展示共用助手在 `core/search/labels.rs`，记账和邮件标签分别在 `labels/{finance,mail}.rs`。这些路径调整不改变原调用入口。

第一批职责整理（`c035f06`）的 check-server.sh 通过：70 项单元测试、159 项进程／HTTP 测试，另 1 项手动邮件浏览器夹具保持忽略；Shell 语法、fmt、严格 Clippy 和正常构建通过。隔离浏览器确认首页与五模块加载、待办新建及编辑，无控制台错误。未重复运行完整浏览器或性能矩阵；未新增运行时、构建依赖或业务功能。后续批次的验收结果单独记录，不由此结果代替。

同日第二批将五领域静态资源清单与公共资源分开，路由和离线缓存共用一份清单，并细分 MCP 输出合同、记账规则／重放和日程查询。整理后的完整 check-server.sh 再次通过 70 项单元＋159 项进程／HTTP 测试（1 项手动夹具忽略）及全部质量门禁；87 个 MCP 输出 Schema 与整理前逐项相同。此后进入缺陷与性能工作，结果按实际变更另记。

随后首批缺陷／资源修复于 09:02:38 +08:00 开始完整检查，84 项单元与 160 项进程／HTTP 测试、Shell 语法、fmt、严格 Clippy 和正常构建全部通过，另 1 项手动邮件夹具忽略，见本地 `target/efficiency-acceptance.log`。新增回归覆盖连接取消／关闭、引用与分页索引、字节页／重启补 ACK、MCP 日志兼容与单页版本、午夜筛选、重复窗口、账期投影及净零流水引用；备份原始 JSON 非规范编码仍拒绝。邮件延迟正文、稳定空同步、ACK 请求丢失恢复和项目／父任务标题索引由隔离浏览器验证。后续改动只按实际影响复验。

schema 21 邮件收据规则版本修复于 09:20:30 +08:00 开始完整检查，87 项单元和 160 项进程／HTTP 场景及全部质量门禁通过，1 项手动夹具忽略（`target/mail-rule-acceptance.log`）。之前格式换行和示例的 Clippy 建议已修正；它们不计作验收成功。测试文件进一步按 MCP 日程功能、项目生命周期／恢复／旧库、密码库密码学夹具拆分，原函数名和断言保留。

同一隔离浏览器确认仅密送邮件被模拟 Graph 接受；源端编辑产生冲突后另建独立草稿，打开时不创建服务器草稿或新操作，改正文、保存本机、重载恢复再明确保存后，逗号姓名／单标签、实际附件引用与关联仍完整。新草稿为 `new`、来源为空，原 `forward` 草稿、原冲突及远端改动均保留；操作数没有增加。日历抽出渲染模块后，月／周显示同一事件，选次日议程为空，无控制台错误。测试服务、对端和私有目录已清理。

之后仅复验受影响的邮件／资料备份路径：搜索索引逐条校验、BLOB 借用和 Cloud 附件移入后，7 项邮件单元和 3 项实际 Graph／Cloud／资料 HTTP 备份场景通过；邮件重放再改为借用上下文后，8 项邮件单元及 2 项 Graph／Cloud 场景通过。新增回归约束错误索引拒绝、附件字节等价及历史借用／规则版本语义。没有因这些有限优化重复完整业务矩阵；当前测试清单有 90 项单元，不将该数字写成一次完整运行结果。

日程／记账的网页冲突规则随后分别归入各领域 `conflict-data.js`，公共面板保持原比较／决定流程。静态资源场景 1 项通过；真实浏览器加载两页无错误，并核对完成时间、普通待办重建身份、重复待办／结束系列／有例外系列的重建限制、跳过项禁手动合并、账户禁重建和交易金额整组字段。50 个标签、4 组字段及原面板门禁静态对照一致。收尾 fmt 与全目标严格 Clippy 通过。

资源示例的生命周期另补 SIGINT／SIGTERM 取消处理：独立构建及一次受控 SIGINT 验证通过，确认自有服务回收、私有目录清理且不输出不完整报告；没有为此重跑性能基线。同步系统调用的等待边界见[性能与资源](performance.md)。

最后将 `src/core/storage/tests.rs` 的连接保护、迁移引擎和日程／记账／所有者／邮件迁移场景归入 `tests/`，5 个共用辅助函数集中在 `tests/support.rs`。16 个测试的函数名、属性和正文逐项比对一致；fmt 检查及这 16 项存储测试通过（测试 5.37 秒），不重复其余业务验收。该改动不影响生产二进制。

用户随后明确 1 核／700 MB 目标，因此追加一次单逻辑 CPU、700 MB 硬内存上限及禁用 swap 的实际 HTTP 资源样本，1,000 对象和完整落盘／ACK 同步通过，无 OOM；这是新资源约束下的测量，不增加或冒充业务测试数量。完整方法与限制见[性能与资源](performance.md#用户目标1-核700-mb)。

## 测试责任与删减依据

按可观察行为和独立失败条件保留测试。纯解析的边界放在单元测试；配置生效、HTTP、持久化与重启放在真实进程测试。不同领域的事务、旧收据和恢复场景即使结构相近，也验证各自的权威与历史，不能仅因代码相似而删去。

此前工程整理删除 9 个重复或已由业务覆盖替代的早期单元测试，进程／HTTP 场景保留：

| 删除内容 | 保留的验证位置与理由 |
|---|---|
| app/routes/tests.rs 的健康检查、404、405 三项 | core/startup.rs 已通过实际 HTTP 核对精确 JSON、Content-Type 和状态码；同时验证配置、重启和退出。删除独立 oneshot 夹具及仅供它使用的直接 tower 开发依赖 |
| config/tests.rs 的默认监听、端口 0、默认数据库路径三项 | core/startup.rs 验证默认 127.0.0.1:3000、动态端口、启动目录下的默认库和相对路径；IPv4/IPv6、空白和其他非法输入仍由纯解析矩阵验证 |
| config/tests.rs 的非 Unicode 环境值一项 | core/startup.rs 分别向两个真实环境变量传入非法字节，检查退出失败且未创建数据库 |
| storage/tests.rs 的探针表 CRUD 和手写 SQL 事务回滚两项 | 这些测试直接调用 rusqlite，不经过业务命令。core/identity_sync.rs 及 time/finance 的生命周期、重启和真实 SQL 故障场景验证产品实际写入、历史、收据与原子性；存储连接设置、阻塞线程、迁移和损坏拒绝单元测试仍保留 |

该次历史整理前完整验收为 67 个单元测试、136 个进程／HTTP 场景；整理后为 58 和 136，均无失败或忽略，fmt、严格 Clippy 和正常构建通过。测试数量变化只反映上述删减，覆盖依据是表中保留的行为断言，不代表当前邮件验收结果。

测试只创建私有临时数据库、模拟凭据和进程；curl 显式 --noproxy '*'，凭据从临时文件读入，不记录正文或认证头。停止前核对 PID、可执行文件及精确数据库路径，正常退出断言与失败清理共用支持模块。默认地址测试的 3000 端口须空闲；遇到占用先调查，不停止其他服务。10 轮 × 每轮 8 个认证 keep-alive 的退出/重启回归保留在 time/todos/deadlines/concurrency.rs。

## 脚本用途审计

| 路径 | 调用关系与保留理由 |
|---|---|
| scripts/check-server.sh | 唯一完整验收入口；编排唯一质量门禁；进程及资源测试在 core/，继续复用 support |
| scripts/dev-env.sh | 所有 WSL 开发入口使用，仅向子进程补现有 PATH/代理默认值 |
| scripts/calendar-browser-fixture.sh | 正常二进制、私有库和模拟访问密钥。使用 util-linux 的 script 在伪终端生成模拟密钥。退出前核对可执行 inode 和精确 DB 路径 |
| scripts/ui-browser-fixture.sh | UI 工作区隔离浏览器入口；复用正常服务、私有数据库及现有 Rust 邮件协议对端，提供模拟邮件和独立访问密钥；退出由自有停止文件协调清理 |
| examples/resource-baseline/ | 当前可选 Rust 资源测量：私有库、单 CPU、正式 HTTP、逐页落盘及 ACK；包含未计时的响应真实性核对，方法和实测见 performance.md |
| scripts/performance-baseline.sh | 可选 release 构建/运行入口；必要时用现有 uv 准备临时 Python |
| scripts/performance-baseline.py | 上一入口的实际数据生成、HTTP/CLI/并发计时及清理；Python 标准库 |
| scripts/performance-query-plan.rs | Python 用 rustc 链接同版本 bundled SQLite，取得真实查询计划；非第二套性能入口 |
| scripts/performance-browser-probe.js | 仅供隔离页 DevTools，点击到完成状态后双 rAF；正式页面不引用，stop 后移除 |
| scripts/check-environment.sh | 独立工具链/代理/依赖下载诊断，使用临时 Cargo 缓存；不是应用验收重复项 |

性能 Rust 辅助程序与浏览器探针测量对象不同，环境检查使用空缓存验证依赖下载，不并入日常验收。清理脚本前同时检查源码调用和本表的手工入口，不能把未被 check-server.sh 调用视为无用。

## 原生前端维护

web/time/、web/finance/、web/material/、web/mail/、web/vault/ 是五个领域主目录，页面/样式和功能实现集中于各自目录；通用浏览器能力在 web/shared/。根目录两个 *.js 只启动 page.js；finance-snapshot.js 保留原 URL 的显式导出。没有新增包管理清单、前端构建系统或运行时依赖。修改内置资源后须正常 cargo build 并重启隔离夹具，再重新加载浏览器；当前服务不是从磁盘热读 web。

各领域的 session.js 拥有连接、编辑票据和界面锁，业务和冲突写入都走 commit/sendPending。shared/access.js 管理 Cookie 登录、每页独立 IndexedDB 与 Web Locks。shared/requests.js 统一请求发送、回执分类及持久槽更新。shared/sync.js 按整页验证、持久保存、确认顺序恢复，并处理游标已保存但确认丢失的续接。新增领域资源只登记该领域 Rust page.rs 的 `ASSETS`；首页与公共资源分别登记 app/home.rs、core/http/shared_assets.rs，app/assets.rs 为路由与离线 manifest 共用组装入口。core/assets 测试遍历 web 文件与 import，验证 MIME、安全头及缓存。

当前 UI 使用锁定版本的 `web/shared/basecoat-1.1.0.min.css`、共享 `workspace.css` 和原生 `shell.js`。CSS 顺序为 Basecoat → 共享工作区 → 领域布局；颜色使用共享设计变量，避免领域重新定义独立主题。Basecoat 许可在 `licenses/basecoat-1.1.0.txt`，升级须同时核对上游版本、许可、CSP 兼容及资源大小。没有运行时 CDN、远程字体、Tailwind 浏览器编译或新增前端构建步骤。

单人日常打磨的领域入口为 `time/todos/quick.js`、`time/preferences.js`、`finance/entry-defaults.js` 和 `mail/message-order.js`；共用偏好容错在 `shared/preferences.js`。日程快捷动作要验证查看版本、完整计划／关系保留、重复发生项稳定身份与未知结果原样重试；记账默认值要验证已删除／尚未开账端点、两端金额清空及草稿核对；页面加载与偏好恢复不能产生业务写入。邮件新增 `mail_chronological_pages_and_mcp_cursor_reject_new_mail`，覆盖正式 HTTP 与官方 SDK 的完整分页、变更拒绝与查询一致性。真实浏览器证据及本轮结果见[单人日常使用打磨](32-solo-daily-polish.md)。

共享外壳负责侧栏、顶部状态和标签页的可见性，领域仍负责编辑状态。需要打开折叠区或隐藏视图时调用 `revealPanel()`，保留原对象 ID、深链、表单事件和提交锁；不要通过重建表单节点丢失本机草稿或未确认请求。恢复工具收进状态详情后，异常、离线和未知结果仍须让用户发现并能到达原处理操作。密码库展示改动必须继续经过原有锁定清除回调，不能把解密内容复制到共享外壳或普通草稿。

首页 `home/dashboard.js` 只组合现有待办 API 与已验证记账同步快照；待办分类依据服务端返回的日期，金额复用记账的精确字符串格式化。新增工作台展示不得新建业务权威、跨币种相加或把快捷新建变成自动写入。静态清单的内容哈希由 `app/offline.rs` 自动更新，测试与预览应确认新清单完整可取，不能通过清除站点数据掩盖升级或草稿恢复问题。

按一项功能组织单个文件，复杂功能再拆有明确名称的子功能，具体边界见[架构](02-architecture.md#文件组织与阅读顺序)。后续维护优先使用现有 Rust／PowerShell 工具，不新增 Python／Node 开发依赖。既有原生 JavaScript 是浏览器代码，历史辅助检查不会变成运行或构建服务。

## 浏览器与性能

UI 工作区改动可使用下列入口同时启动正常服务和本机模拟邮件提供方；默认端口为 3391，可用 `PHUB_UI_PORT` 选择其他空闲端口：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env PHUB_UI_PORT=3391 /root/Project/scripts/ui-browser-fixture.sh
~~~

脚本调用显式忽略的 `mail_workspace_browser_fixture`，输出隔离页面地址、模拟提供方 origin 及私有访问密钥文件路径；不在日志输出密钥值。夹具只连接本机协议对端，预置 Graph 的 30 封含不同时刻、同时间和缺时间的模拟来源邮件、Gmail 多标签/实际 MIME 邮件及 Hub 草稿；`tests/support/ui_browser_seed.rs` 通过正式 API 创建日程、记账、资料及旧版本冲突样例，密码库由验收者以合成主密码初始化。不要使用真实邮箱、真实密码、真实数据库或已有用户浏览器状态。端口占用时换空闲端口，不停止不属于本次夹具的进程。按 Ctrl+C 或终止该入口后，脚本通过自有停止文件通知 Rust 夹具回收自己的服务、对端和临时目录；重新启动生成新的数据世代。先停止夹具再重编译正常二进制，避免运行中的可执行文件被替换而触发退出身份保护。实际结果见 [UI 交付记录](31-ui-redesign.md)和[日常打磨记录](32-solo-daily-polish.md)。

按改动范围在代表性桌面尺寸与约 390px 手机尺寸验证真实页面，记录截图和具体操作结果。共享交互改动应核对模块导航、标签页键盘操作、深链到原对象、编辑／关闭、离线草稿恢复、手动冲突、退出，以及密码库解锁后锁定时的明文清除；邮件还应核对手机返回、独立写信、显式发送与未知结果入口。样式调整查看溢出、焦点和明暗主题，资源调整查看新增 CSS／JS 字节数、请求数和离线完整加载。已通过且不受后续修改影响的检查不重复执行，只有发现性能风险才追加针对性测量。这些是当前验收方法，不代表本轮已取得相应结果。

真实 Hosted 的功能回归需要已启动的私有 Mox、回环 DNS/SMTP 接收端；默认 `cargo test` 明确忽略这些测试，不触达任何邮件服务。只使用 `/tmp/personal-hub-hosted.*` 配置和 `mailbox-fixture.test` 域，收件人由本机 `mx-fixture.test` 对端接收。入口：

~~~sh
PHUB_TEST_MOX=1 \
PHUB_TEST_MOX_CONFIG=/tmp/personal-hub-hosted.XXXXXX/mox.conf \
PHUB_TEST_SMTP_STATE=/root/Project/target/mail-hosted/smtp-proof \
cargo test --locked mail_hosted_actual_provision_imap_send_delivery_and_backup -- --ignored --nocapture

scripts/mail-hosted-hub-fixture.sh /tmp/personal-hub-hosted.XXXXXX/mox.conf
~~~

第二个入口先核对默认 3393 未占用，只创建/回收自己的 Hub 临时库及协议对端；Mox 及 SMTP 对端由各自夹具管理。它输出私有 owner key 文件路径、Hosted 地址、Graph/Gmail 模拟端口与停止文件，不打印密钥值。预置源邮件是实际 SMTP 入站的合成正文和二进制附件。收件的原件副本与对端收到的实际 MIME分别核对，不能把 Sent 副本当作投递证据；具体测试结果见阶段清单。

邮件复用 `tests/support/mail_provider/` 的独立 TCP 协议对端，模拟已核对的 Graph v1.0、Gmail v1 和 cloud-mail 正式路径与响应，生产代码不含测试入口。`mail/http.rs` 两项综合场景覆盖 Graph code＋PKCE／刷新、子目录／分页 delta、完整 JSON／MIME／附件、远端草稿复用、发送接受及响应丢失后重启不重发；cloud-mail 覆盖两账户同远端 ID、51 条分页／空已发、UTC 来源时间、本地草稿竞争、明确发送、schema 18 升级保留旧收据，以及实际 BLOB 备份恢复和篡改拒绝。新增 `mail/http/gmail.rs` 与 `graph_recovery.rs` 验证 Gmail OAuth/PKCE、完整分页/history、稳定草稿 ID、新 SENT 消息 ID、Cc/Bcc、原生固定回跳、撤权重连和中途刷新。真实 Hosted 集成通过显式开启的隔离 Mox 场景验证，普通 Cargo 回归不启动真实邮件服务；方法见[自建邮箱](selfhost-mail.md)。`mcp/mail.rs` 复用同一对端并校验正式 SDK 的实际输出 Schema。当前这些场景已通过必要隔离验收，不另建逐接口矩阵或重复全量测试。

浏览器可单独启动忽略的 `mail_provider_browser_fixture` 测试，使用其输出的隔离 origin 和模拟密钥路径，为正常服务配置邮件环境及实际浏览器回调端口。此入口只在测试中存在，须手动停止，不能当作生产服务；不复用真实凭据或账户。邮件 `/mail` 核心操作、窄屏和键盘闭环只按本次新增范围验收。完整配置见[邮件合同](mail.md)。

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env PHUB_BROWSER_PORT=3307 /root/Project/scripts/calendar-browser-fixture.sh
~~~

在 http://127.0.0.1:3307/ 使用脚本输出的模拟访问密钥登录，从首页进入五模块；邮件外部操作另需上一段的模拟提供方配置。先核对 Windows 和 WSL 端口，验收使用独立浏览器状态。其他程序以同一密钥创建自己的同步上下文。按改动范围验证刷新、页面切换、原请求恢复以及桌面和 390 像素交互。重用验收端口时，新的临时库有不同世代，需在登录后明确重新接入。夹具核对可执行文件身份和精确临时 DB 后退出并清理目录。

同一夹具的 /finance 用于周期账单创建/编辑、未来/待处理/已处理、手动确认、关联交易编辑删除、跳过/结束/删除及双设备冲突。未知结果在临时页面使用 DevTools Fetch 资源拦截模拟，结束后清除拦截及视口覆盖。恢复用例使用私有恢复副本，分别截断尚未到达服务端的 ack 和已返回 200 的 ack，核对下次请求的游标及写入门禁。可把成功写回执替换为缺失字段的 JSON，确认刷新后按原正文重试只产生一笔变更。窄屏同时检查文档和冲突面板的 scrollWidth。

新的低资源测量优先使用[性能与资源](performance.md#单-cpu-的实际-http-样本)中的 Rust example。它不增加解释器依赖；默认 1,000 对象的实际 release 测量与 51 对象的工具边界冒烟均已完成，二者用途和结果分开记录。

下面保留旧阶段专用性能入口及数据口径，便于需要时对照当时的记账／日程结果；本次维护没有调用该 Python 工具，也不把它作为日常验收依赖。

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/performance-baseline.sh
~~~

固定 release --locked；daily/large/near 三档模拟数据（包含 400/8000/18000 笔记账交易，部分分布于不同历史日期，以验证增量重放）；HTTP 包括 JSON 解码，页面绘制单独测量。默认暖查询 25 次，完整基线/全部摘要分页各 5 次，备份 create/check 各 3 次；P50/P95 最近秩，小样本不能证明吞吐上限。不清 OS 缓存，不设置脆弱 CI 时间阈值。可用 --profiles daily large 缩小复测；--serve-browser large 提供同数据的独立页面夹具。记账查询/写入、分类索引 seek、账户余额与严格备份也使用同一入口；记账币种/金额由运行时精确整数夹具生成，备份严格检查其全部收据。查询计划使用同一个 bundled SQLite，记账日期和端点必须走对应索引。新记账验收只使用临时数据，不执行 AccountingApp 的构建或测试。性能方法原始结果见[截止](history/17-todo-deadlines.md)、[计划](history/18-todo-planning.md)、[日历基础](history/19-calendar-completion.md)历史报告。

不为纯文档或路径整理机械重跑完整浏览器/性能矩阵。变更可能影响查询、展开、校验或渲染时，使用相同数据与方法比较。日志和截图只留本地忽略目录；正常进程、SQL/I/O 回归不构成断电或硬件故障证明。

MCP 自动化仍登记在 tests/device_sync.rs，复用原 Fixture/Server/HTTP/备份和进程核对。owner.rs 封装真实密钥 CLI 和 HTTP 换取会话，replica.rs 维护原持久模拟端。默认完整验收执行全部 Linux MCP 场景。Windows 适配器的构建和本机启动配置见[MCP 合同](mcp.md)。

周期账单规模数据继续使用同一性能入口：daily/large/near 另含 16/250/900 个计划，各有 24 个处理事实（跳过/确认各半）。公元 1 年开始的长期欠期与 9999 年窗口直接定位；复合成功收据由运行时夹具生成并经正常严格备份校验。指标包含计划、待处理、已处理页、远期窗口/详情、完整已处理分页和“读取详情+手动确认”的两次 HTTP 总耗时。阶段 22 记录 daily/large 的实际数量、P50/P95 与候选检查数，未运行 near。

## Android 开发与验收

五应用工程、独立 Windows 工具链、构建副本与 AVD 使用 [android/README.md](../android/README.md) 的 PowerShell 脚本；不在 UNC 上直接执行 Windows Gradle，不在副本改源码。Rust 服务仍使用本页原有入口，本轮没有新增生产接口。

常用定向任务为 assembleDebug、testDebugUnitTest、assembleDebugAndroidTest 和 lintDebug，可通过 build.ps1 -Tasks 传入 Gradle 的模块限定任务。设备脚本只接受本轮隔离 loopback 服务和模拟密钥文件，先核对独立 AVD 后才安装测试包。测试读取实际业务 UI、Room、Android Keystore 和模拟服务，不能用构建通过代替真实界面验收。

同步故障注入在 shared/src/androidTest 的进程内 RecoveryProxy 中，转发到真实 Rust，分别截断 ACK 与成功回执、注入 Room 事务失败、验证旧身份重登和原请求去重。它只编入测试 APK。五模块截图及日志在被忽略的 android/verification，最终 APK 在 android/artifacts；源码文档只登记可复现步骤和真实结果，不提交构建产物或凭据。完整服务端验收仍在产品交付前运行一次 check-server.sh。
