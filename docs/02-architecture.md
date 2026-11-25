# 架构与模块边界

## 当前实现

客户端形态：网页聚合五模块，五个原生 Android App 分别对应日程、记账、资料、邮件、密码库，本地数据独立。各端直接复用领域 HTTP 权威和公共认证／恢复合同，不依赖网页 DOM 或 MCP；模块同步合同与操作边界见[客户端合同](native-clients.md)。

Personal Hub 是单个 Cargo package、一个主要服务的 Rust 模块化单体。沿用 Axum/Tokio、Serde/tracing、rusqlite bundled SQLite/Backup API 和 spawn_blocking。当前为 **schema 23、全量同步协议 15、模块同步合同 2、冲突 API 1、备份格式 1**。同一二进制增加 MCP 命令模式，薄适配器作为已运行服务的 HTTP 客户端；rmcp 3.8.0、reqwest 0.13.5、jsonschema 0.60.2 保持；所有者访问密钥复用 getrandom 和 SHA-256，MCP 终端隐藏输入使用 rpassword 7.5.4。邮件凭据加密使用 RustCrypto aes-gcm 0.10.3；邮件包含 Graph、Gmail、cloud-mail 与 Hosted 四种来源，使用 mail-parser/mail-builder 处理 MIME；本轮隔离验证与真实接入边界见[邮件阶段清单](35-mail-next-stage.md)，未连接真实外部邮箱。

产品模块名称为 **日程、记账、资料、邮件、密码库**。已实现的日程代码在 `src/modules/time/`、页面在 `web/time/`；记账对应 `src/modules/finance/`、`web/finance/` 和 `/finance` API。目录、路由、同步类型及持久标识沿用技术名称，本次术语澄清不重命名它们。

日程模块包含独立计划／截止／完成时间的待办、单次及基础重复事件、项目／时期、层次结构、任务主要归属／多关联和子任务。当前规则见[日程关系](time-projects.md)、[执行时段](time-execution.md)及[重复待办与提醒](time-recurring-todos.md)。这些能力接入同一网页离线、同步及冲突机制。历史目录映射与分阶段验收保留在[阶段索引](06-phase-one.md)，当前完整范围见[产品范围](01-product-scope.md)。

~~~text
src/
  main.rs                  # 进程入口与命令行参数分派
  app/                     # 命令分流、生命周期、路由组装与统一静态资源表
    mod.rs                 # 应用启动、路由组装与公共状态
    assets.rs              # 首页、共享与五领域资源清单及离线 Shell manifest
    runtime.rs             # 服务生命周期、单连接准入、SIGTERM 停机与阻塞排空
  mcp/                     # stdio/工具 Schema、固定 HTTP、基线、私有日志及写入协调
    mod.rs, config.rs      # MCP 命令入口、协议周期与配置校验
    client.rs, session.rs  # 受限 HTTPS/回环 HTTP 客户端与串行会话
    state.rs, baseline.rs  # 冻结操作日志、流式校验、分类型全量基线拉取与核对
    writes.rs              # 统一写前基准检查、请求准备与手动冲突决定
    private_fs.rs          # 私有状态目录与原子替换；private_fs/{unix,windows}.rs 平台实现
    schema/                # mod.rs 公共工具与分派；{time,finance,mail,material}.rs 领域工具合同
  core/
    config.rs              # 服务配置与纯解析
    dates.rs               # 严格日期/IANA/DST 与时间戳解析工具
    identity/              # mod.rs 上下文/范围；auth.rs 会话密钥；http.rs 登录；owner.rs 本机命令
    storage/               # mod.rs 连接准入与错误辅助、schema.rs 检查、migrations.rs 原子迁移、tests.rs
    http/                  # mod.rs 固定错误/Reply/查询串校验/响应头；assets.rs 公共静态资源与安全头
    sync/                  # mod.rs 门禁与 EntityAdapter 合同、changes.rs 同步流、http.rs、conflicts/ 手动决定
    search/                # mod.rs 跨模块只读搜索/引用与 SearchSource 合同
    backup/                # mod.rs BackupDomain 合同与命令/清单/校验恢复、storage.rs 快照与安全文件、tests.rs
      validation/          # mod.rs 与 access.rs（公共历史/收据/范围校对，各领域规则留在 modules/）
  modules/
    mod.rs, query_plans.rs # 领域静态组装清单与作用域/参考查询计划测试
    time/
      mod.rs, page.rs      # 日程入口、页面 HTML/CSS 与单份 ASSETS 清单
      dates.rs, relations.rs # 日程日期/重复规则算术与有限父子/项目归属图
      calendar.rs, events.rs, projects.rs # 范围联合投影、单次事件与项目/时期权威
      todos/               # mod、rules、queries、http、tests、tests_execution
      todo_series/         # 重复待办模板与实例物化；mod.rs 与 http.rs
      recurrence/          # 重复事件系列；mod、queries、http、tests
      validation/          # mod、calendar、tasks 日程历史与收据核对
    finance/               # mod、money、rules、storage、queries、validation、http、page
      bills/               # 月计划与账期处理事实；mod、http、tests
    vault/                 # 密文头/条目、有限外壳、历史核对与页面；mod、validation、http、page
    material/              # 笔记/文件/书签、不可变 BLOB、历史核对与页面；mod、validation、http、page
    mail/                  # mod、config、secrets、storage、effects、rules、commands、queries、oauth、hosted_auth、http、page
      driver/              # 同步、动作分派与来源驱动：mod、actions、sync、gmail、hosted
      providers/           # 来源协议与 MIME：mod、cloud、gmail、graph、hosted、hosted_imap、mime
      validation/          # mod、private、tests 邮件历史与 BLOB/搜索核对
migrations/                # 1–22 保留；23 追加邮件规则3、Gmail授权及Hosted开户恢复
web/
  calendar.js, finance.js   # 旧脚本 URL 的两行模块启动入口
  domains.js               # 静态组装五领域同步/冲突/离线/引用适配
  finance-snapshot.js      # 旧资源 URL 的显式导出兼容入口
  time/                    # 日历视图、事件、系列、会话及时间显示；todos/为待办编辑/显示/时段
    calendar-view.js       # 接收当前状态并渲染；calendar.js 保留请求、导航和票据
    conflict-data.js       # 日程候选、分组字段、完成/跳过和重建规则
    styles/source/         # 按职责维护样式片段，编译期拼成一个CSS响应
    templates/source/      # 页面主体与各编辑对话框，编译期拼成原HTML响应
  finance/                 # 页面/样式、账户、交易、预算、会话、统一模态框
    bills/                 # 计划管理、账期处理与分页
    conflict-data.js       # 记账候选、账户重建限制和完整金额字段组
  vault/                   # 原生 Web Crypto、内存密钥、加密草稿与专用冲突
  material/                # 资料三类型编辑、文件上传下载、草稿与手动候选
  home/                    # 实际工作台、五模块入口与有限全局搜索
    dashboard.js           # 现有待办查询与记账同步快照的只读展示
  mail/                    # 账户/阅读/写信、离线草稿、正文缓存和显式操作队列
    compose-data.js        # 地址表示、收件摘要与回复/转发数据构造；compose.js 管理编辑状态
  shared/                  # DOM、全站访问门、持久上下文、冻结请求、基线与静态壳（无领域硬编码）
    basecoat-1.1.0.min.css  # 锁定版本的预编译组件样式，本地内置；许可在 licenses/
    workspace.css          # 共享设计变量、控件、侧栏、顶部工具区和明暗主题
    shell.js               # 公共导航、状态详情、标签页与可见区域展开；不拥有领域写入
    preferences.js         # 可选本机界面/录入偏好；不保存业务正文、凭据或写请求
tests/android_recovery_fixture.rs # 独立 Android 空恢复夹具
tests/device_sync.rs       # 单一进程/HTTP 测试二进制的模块入口
tests/device_sync/
  mcp/                     # mod、account、domains、finance、recovery、time
  core/                    # mod、assets、backup_{baselines,io}、identity_sync、install、module_sync、owner_access、reconciliation、search、startup
  time/                    # mod、calendar、events、projects、recurrence、recurrence_recovery、todo_series 及 todos/{mod,deadlines,execution,planning,recovery}
  finance/                 # mod、entries、recovery、bills、bills_recovery
  material.rs              # 笔记/文件/书签、分页及实际字节恢复
  mail/                    # mod、providers、gmail、hosted、hosted_resources
  vault.rs                 # 密文外壳、AES-GCM 历史与备份恢复
tests/support/             # mod、backup、http、mcp、process、replica、ui_browser_seed 及 mail_provider/{mod,providers}
examples/resource-baseline/ # 可选 Rust 资源测量；参数、私有夹具、HTTP、样本与统计分离
~~~

mod.rs 主要声明模块、必要导出和简短组装，具体规则放在职责明确的子文件。没有多 package workspace、通用实体平台、trait 注册表、空业务模块或插件运行时。自建域名邮箱额外运行成熟邮件组件 Mox；它拥有 SMTP、IMAP、原件与投递队列，Hub 仍是唯一业务服务。

## 文件组织与阅读顺序

2026-11-11 将本轮开始的 `7671896` 与本轮整理结果按已跟踪物理行比较：Rust 生产源码最大文件由 1,002 行降为 348 行，超过 500 行的文件由 9 个降为 0；网页 JS 最大由 722 行降为 459 行，超过 500 行由 1 个降为 0。专用 Rust 测试／夹具最大由 833 行降为 481 行，超过 500 行由 12 个降为 0；最后将存储连接保护、迁移引擎和各领域迁移分组，完整场景与断言保留。统计排除文档、迁移、CSS、HTML；行数用于观察整理结果，不是强制拆文件的门槛。

随后针对源码与测试过度碎片化（`src/` 320 个文件平均约 117 行、41 个不足 25 行；`tests/` 127 个文件平均约 186 行）做了适度合并整理：按职责内聚与完整业务链路重构目录，使 `src/` 归并至 112 个 `.rs` 文件（合计 36,887 行，平均 329.3 行，最大 `src/core/storage/tests.rs` 701 行，仅 3 个根／模块声明文件不足 25 行，0 个超过 750 行），`tests/` 归并至 52 个 `.rs` 文件（合计 23,758 行，平均 456.9 行，最大 `tests/device_sync/time/calendar.rs` 846 行，仅 3 个根／模块声明文件不足 25 行，0 个超过 900 行），同时保持 HTTP 接口、数据库 Schema、同步协议、MCP Schema 与测试断言不变。

从 `src/app/mod.rs` 看服务组装，再进入对应 `src/modules/<领域>/` 的入口、HTTP、规则和存储；网页在同名 `web/<领域>/`，真实进程场景在同名 `tests/device_sync/`。日程的时期、项目、子任务和重复待办都留在 time 内。MCP 是适配层，不保存第二份领域权威；其工具合同和请求准备同样按五领域归类。

通用认证、存储、HTTP、日期解析、同步、搜索、备份协调放 `src/core/`（不导入具体业务领域，通过编译期静态适配描述介入各领域）；共享网页访问状态、草稿、请求和 DOM 工具放 `web/shared/`（不导入业务目录或硬编码领域路由），由 `web/domains.js` 静态组装五领域前端适配；测试夹具放 `tests/support/`。领域内部共用实现留在各自领域目录，同级领域间不直接横向导入，跨模块的固定查询／一致性适配由 core 中明确命名的静态适配接口协调，不建立任意实体或动态插件运行时。网页公共冲突面板只负责比较、显式选择和决定协议，由领域会话传入适配与跳转配置，保留两页跨领域核对能力；邮件、资料和密码库仍跳转各自专用页面。

单个文件尽量承担所属模块的一项完整职责或完整业务流，避免过碎子目录跳转或将整个模块塞进单个大文件。入口文件负责组装和导出，领域特有规则留在领域内部，不为了缩短文件放入公共工具。行数只提示检查职责，不能替代边界判断，也不通过压缩代码缩短文件。测试按行为分类，共用夹具只保留一份，完整业务场景不拆碎断言。网页 HTML/CSS 片段在 Rust 编译期拼接，保留原 URL、内容顺序和请求数；JavaScript 继续使用原生模块，无新构建服务或运行时依赖。

## MCP 适配边界

`main.rs` 在 Linux 服务配置之前将 MCP 命令交给 `mcp/mod.rs`。Windows 可构建同一 Cargo package 的本机适配器，服务器运行入口在 Linux。`mcp/mod.rs` 处理 SDK 生命周期和能力，`schema/mod.rs` 与 `schema/{time,finance,mail,material}.rs` 组装各领域的 87 个任务工具，只读配置发现 37 个（含输出 Schema 校验）。`writes.rs` 与 `session.rs` 只映射有限正式 API 并协调公共读基准与领域请求准备。`client.rs` 固定所有者配置的 HTTPS origin 或开发回环 HTTP 地址，禁代理、重定向和自动重试。服务端以所有者会话认证访问并独立核对同步身份。

`session.rs` 在一个上下文串行协调所有工具，运行时执行只读限制及未确认禁写。`writes.rs` 在指定版本展开一次 patch 或准备明确的冲突决定。`state.rs` 保留模型、持久化操作日志与一致性验证，在发送前原子持久保存完整原请求与固定世代，按原格式 1 的字段顺序流式计算 SHA-256（不复制整份状态或建立完整 JSON 缓冲），恢复原内存 integrity 字段；保存失败继续由 Session 停止后续操作。`private_fs.rs` 与 `private_fs/{unix,windows}.rs` 提供两端的私有文件校验、启动和日志互斥及状态发布；摘要与发布分别使用固定 64 KiB 缓冲，发布先刷新缓冲、同步文件，再原子替换完整日志。Linux 使用 Unix 权限和目录同步，Windows 使用本机 ACL 和写穿透替换。普通重登先核对日志绑定，再更新程序会话。完整接入和故障恢复规则见 [MCP 合同](mcp.md)。

`baseline.rs` 负责快照验证、关联核对、单页应用准备与拉取／落盘／确认，覆盖全部十种同步类型、五种记账 kind、五种邮件 kind 和三种资料 kind。单页应用只暂存本页对象的覆盖表，同一页重复更新按前一版本连续核对；整页验证成功后一次应用，不再复制完整状态，无效页不改原缓存。密码库完整网络快照验证后只保存身份、版本及头关联元数据，其他类型保存完整快照，应用连续 sequence 后逐页确认磁盘已保存的 cursor。直到最后一页、关联核对和服务端基线全部完成才开放业务写入。各类型复用正式领域的快照/精确金额校验；finance::Snapshot::valid_public 只是复用现有 Data::validate 的公共 JSON 形状检查，不执行 SQL、不改变写入/备份重放算法。MCP 规范日期版本与领域同步协议独立。工具、授权、配置及错误合同只在 [MCP 使用](mcp.md)维护，证据见[阶段 24](history/24-mcp-delivery.md)。

## 数据权威和依赖方向

系统只有一个所有者，各端共享同一份逻辑数据。`identity/http.rs` 管理登录标记、Origin、Cookie 和 HTTP 响应，`identity/auth.rs` 校验访问密钥、会话、客户端证明与认证事务，`identity/mod.rs` 维护上下文、范围与期限规则，`identity/owner.rs` 承载本机 owner 命令负责初始化、旧库转换、轮换和撤销。devices 承载各客户端的游标与幂等身份。安全属性、期限和部署边界见[认证合同](26-owner-access-sync-design.md)。

`sync/conflicts/`（`mod.rs` 与 `decisions.rs`）在正式领域产生持久 409 时保存共同基准、本地候选和冲突时远端。运行时与 schema 13 起的备份校验共用候选标识、历史投影和决定校验。决定保存查看版本，apply 再次核对后调用领域内有限的 sync 适配，在传入事务内执行正式规则。第三次修改、永久删除、基准缺失和未知结果的路径见[冲突合同](26-owner-access-sync-design.md)。

todos、events 分别保持原待办和单次事件权威；新增 calendar_series 保存整个重复聚合的当前权威。一个系列包含默认事件、规则和按原位置排序的独立 Exception 记录。实例键为（系列 ID，零基 position）；显示 ID 为 s:<系列 ID>:<position>。未修改实例按规则重建；单次修改/取消必须保存权威例外，查询投影本身不能写入或同步成另一套权威。

每个例外保存完整单次 EventData 或显式取消状态（可通过新增恢复操作撤销该位置例外）。改期保留 position，查询独立检查所有改期例外的实际区间，排除原位置。整组删除为父系列永久 tombstone，隐藏全部子实例，包括移至远处的例外。历史快照和旧收据保留删除前内容。

待办截止保存在 todos.deadline，不在 events/calendar_series 建第二份数据。日期型是公历日期；时间点型是规范 UTC 纳秒和输入/编辑用 IANA 元数据。修改截止、标题、完成和删除共享同一 todo version、todo_requests 与全局历史。GET /events 保留原 events 数组，保留 todos 截止数组，新增 todo_plans 计划数组；其中直接返回同一 todo 快照，没有投影 ID、投影版本或独立收据。todos.plan 保存一个可空定时区间（UTC 纳秒起止与 IANA 编辑元数据），不写 events/calendar_series。计划、截止和 completed 分别维护，共用同一待办版本和事务。

app 只组装。日程 HTTP 进入公共认证事务和世代/协议门禁，再调用领域规则、查询或写入。rules 不执行 SQL，commands 不新开事务。calendar.rs 在同一认证事务中组合各日程权威的只读投影，events 负责单次事件权威。schedule 负责直接日期算术、时区和窗口定位，queries 负责行解码、展开及投影。

公共身份、配置、HTTP 和存储连接不读取业务模型。`core/sync/mod.rs`、`core/search/mod.rs` 与 `core/backup/mod.rs` 只定义编译期静态适配描述（`EntityAdapter`、`SearchSource`、`BackupDomain`），各领域的同步行解码、冲突候选、搜索投影与历史备份校验留在各自领域模块内，并在 `modules/mod.rs` 统一汇总；旧 `/sync/push` 仍只写 `sync_records`。

项目／时期保存在 time_projects，任务关系保存在 todos.relations；两个具体父子图不构成通用实体平台。任务关系与标题、计划、截止和完成共用 todo version；不推导或继承其他对象字段。新增请求保存执行前 reference_sequence，备份按全局历史的当时引用状态复用关系检查，旧收据不改写。完整模型、删除约束和迁移 15 边界见[日程关系合同](time-projects.md)。

## 时间和整组编辑合同

原单次事件类型和语义保持：明确偏移时间点规范到 UTC 纳秒，IANA 用于本地输入与显示；缺口拒绝，歧义由页面明确选偏移；全天为独立半开日期区间。

重复开始按系列事件时区的本地日期/时刻推导，持续时间为起始两个时间点的精确经过时长；全天按日期天数延续。未来缺口跳过该位置并计次，折叠取较早时间点；起始本身保持调用者明确选择的时间点。月末/闰日取目标月最后一天，不累积漂移。起始计次，取消不补次，until 包含系列本地开始日期。服务器不使用 OS 本地时区。

无例外时整组可改规则和时间，同一 ordinal 仍对应同一身份；缩短结束条件可隐藏尾部位置。存在任何单次修改或取消后，规则及完整 time 均锁定，整组只能改标题/描述/地点；原例外完整保留，不随默认字段再次合并。无法安全保留的变更以持久业务冲突拒绝。恢复只移除明确 position 的例外；其他例外仍锁定时间和规则，全部例外移除后才解除锁。父系列永久删除不参与恢复。

范围查询按实际区间重叠，全天先、实际开始其次、完整 ID BINARY 最后排序。窗口 1–366 天，已选事件时最多 1000 活系列、50000 候选/例外检查；所选类别匹配结果最多 10000 合并项，超限整体失败。未选事件不读取/展开系列；关键词无匹配不免除实际展开的预算。每系列二分定位后有限展开，不从极早起点逐日扫描。

## 认证、事务、版本与持久历史

每个数据请求先异步等待单连接准入，再进入 spawn_blocking 获取连接锁并 BEGIN IMMEDIATE，顺序为认证/撤销 → 世代 → 协议 → 解析/基线 → 幂等/版本/游标。等待数据库的请求不占用阻塞线程；已开始的数据库工作即使调用方取消，也持有准入直到实际结束，关闭等待该工作完成。状态、版本、全局历史、成功/冲突收据与 sqlite_sequence 同事务提交或回滚。

系列和单次操作共用系列 version 与 series_requests 命名空间。任意单次写都推进系列版本，因此整组删除与单次编辑不能部分提交或互相静默覆盖。其他类型的版本和幂等命名空间独立。旧 record/event 及 series 操作的持久形状不改，series 新增独立 restore_instance；todo 旧操作保留字段顺序和标签，截止阶段的 create_with_deadline/set_deadline/set_details 原样保留；计划使用 create_with_plan/set_plan/set_planned_details。旧 SetDetails 保留已有计划，新 /details 接口才显式设置或清除计划。Todo 的缺省计划与截止只以“省略字段”表达，禁止重序列化为新增 null；旧成功/冲突直接重放存储响应，验证时与对应历史版本对照。

全量流协议 15 要求客户端理解完整 todo 计划/截止/关系/执行时段/来源及 record/todo/event/series/finance/project/todo_series/vault/mail/material 十种快照和删除标记，全部共用全局 sequence、游标、确认和恢复基线；协议 14 及更早明确拒绝，不能忽略新增类型或关系后确认流。finance 含明确 kind=account/transaction/budget/bill_plan/bill_period，转账双端为单一完整快照。mail 含 account/folder/message/draft/operation，快照引用不可变 BLOB，流内没有凭据或二进制内容。series 快照包含完整规则与所有例外，终端无需服务器提前查询某窗口即可重建未来实例。恢复通过同一完整快照的例外数组移除表达。类别/关键词/窗口仅用于查询，绝不限制统一同步；旧版本阶段演进保留在对应历史报告。

## 迁移、备份与恢复

迁移 7 增加 calendar_series、series_requests，原子重建统一 sync_changes 以容纳 series_id/series_data，并逐行保留旧全局序号和数据。随后迁移 8 仅给 todos 和 sync_changes 追加可空 deadline 列及结构约束；迁移 9 再追加可空 plan 及活待办 JSON 约束。迁移 10 不改 SQL 布局，只用版本标记划定新 restore_instance 持久操作边界；迁移 1–9、旧行/原请求/原收据字节不变。全部待执行版本与 user_version 整体提交，失败整体回滚。

格式 1 严格支持 schema 4–23，按对应迁移前缀建立精确预期结构。保留完整性、外键、历史、序号及旧业务检查；按版本检查系列规则/例外、待办截止与计划、每次转换和成功/冲突收据一致性。截止/计划 JSON 本身须是规范类型化编码，当前状态与末历史完全一致；旧 schema 只允许对应版本待办操作；schema 7–9 明确拒绝 restore_instance，schema 10 才允许并以实际历史前态验证。不能仅扩大枚举而让旧版本误收新请求。全局成功收据覆盖检查已按实测改为一次 UNION ALL、GROUP BY 与 EXCEPT，保留全部逐领域校验，避免按每条历史重复扫描收据。旧原件只读，只有已验证的同一私有恢复副本可升级。

SQLite 一致读事务及 Backup API 包含已提交 WAL；0700/0600、私有准备、NOREPLACE 发布和新路径恢复保持。恢复生成新世代并撤销全部旧设备；新全量身份从零确认全类型基线，新模块身份只确认自己的范围；正常重启不换世代。

迁移 22 为 `devices` 增加不可变 `sync_scope` 与固定 `baseline_target`，旧端默认 `all`；对统一历史增加按模块映射与序号的表达式索引，避免各 App 为翻页读取其他模块的正文。`identity/mod.rs` 定义有限范围，领域 HTTP／正式命令及冲突应用在服务器检查，`/references` 仅保留显式跨域摘要。`sync/changes.rs` 使用独立 `/sync/modules/{scope}/changes`、`ack`；迁移 22 时为模块合同 1 和全量协议 14，当前显式演进为模块合同 2、全量协议 15，模块缺号与全量连续序号的边界保持。

模块流允许全局序号缺号，每个安装身份一次只有一个待确认页面区间。`baseline_seen_cursor=-1` 在模块身份中表示无待确认页，非负值是冻结的投递终点（包括空页）；ACK 后清空，仅接受投递终点或旧 ACK 重试，旧全量字段语义不变。初始目标固定在注册水位，最后一页可跨过其他模块的序号；本模块基线落盘并确认后才解锁写入。正常重登保留范围、页边界、业务请求和游标，换范围需新上下文。备份严格核对范围、投递／确认／基线关系及相应历史，不改写旧请求与收据。

迁移 13 原子追加 owner_account、owner_sessions、owner_login_limit、sync_conflicts、sync_decisions，保留世代、设备/游标、旧请求/收据及连续序号。按用户决定不兼容旧登录，但不删除旧状态、不改写已发送操作。格式 1/schema 13 严格验证候选与原 409 收据/历史、决定与正式命令/结果的一致性；恢复额外撤销会话，原候选保留核对但旧世代不能应用。流的完整快照未改，当时协议仍为 8；冲突 API 独立版本 1。

迁移 14 将旧账号转换为待本机接入状态，移除旧验证表并撤销旧会话。随后明确执行 owner convert 写入新密钥验证值。轮换在同一事务推进密钥 epoch、撤销会话并清空登录限速窗口。转换和轮换保留世代、同步身份、游标、业务表及原请求和收据。schema 13 保留原始校验，schema 14 额外核对可用会话对应当前有效密钥与 epoch。

迁移 23 增加邮件规则 3 和 Hosted 开户恢复表，重建授权表的提供方约束以接受 Gmail，保留既有授权状态、原请求与收据字节。规则 1／2 仍按原合同重放；新增来源、断开连接和新 SMTP 阶段只由规则 3 接受。`thread_id` 缺失及 `bcc` 为空时省略字段，旧快照不补 null 或空数组。Gmail 多标签保留同一消息身份，不把线程合并成消息。Hosted 的原件、IMAP 状态和 SMTP 队列归 Mox；Hub 保存副本、草稿、冻结请求和观察回执。Mox 已接管的队列按 SMTP 重试，Hub 的 unknown 不会自动另发一封。完整配置和备份切点见[自建邮件](selfhost-mail.md)。

## 页面模块与状态所有权

`/assets/calendar.js`、`/assets/finance.js` 仅启动所属领域的 page.js。各 page 通过工厂和显式接口组装功能，不把功能状态放到全局对象。五领域各自的 Rust `page.rs` 维护一份 `ASSETS`，首页资源在 `app/assets.rs`，公共资源在 `core/http/assets.rs`。`app/assets.rs` 合并这七份清单并同时供路由注册和 Service Worker 离线 manifest 使用，URL 与内嵌源码无需登记两次。HTML/CSS 留在领域目录，所有资源复用 `core/http/assets.rs` 的安全响应和 no-store；原页面及兼容 CSS／脚本 URL 保持。

日程页面的 calendar.js 拥有视图、范围数据、筛选和刷新；events.js、todos.js、projects.js、series.js 分别持有自己的编辑/歧义选择或分页/选中状态。dates.js 保留 ICU 格式化器复用和每次 render 清空的展示缓存；原 UTC 端点只在实际输入改变时失效。time/session.js 唯一持有连接、写入队列和 busy/preparing/loading、连接/加载/编辑票据；所有功能共用其 commit/sendPending，锁定通过各功能的 lock 接口组合。

记账页面的 accounts.js 拥有账户与端点清单，transactions.js 拥有交易表单、调整、分类和冻结的筛选/分页，budgets.js 拥有月视图，bills/{plans,periods}.js 分别拥有计划与账期状态。editor.js 统一拥有模态框编辑身份、关闭与删除确认；各功能只提供 operation/reload。finance/session.js 独占连接和未确认请求，冻结正文、键、版本、原会话与世代。读取或连接的旧异步清理只可释放自己的会话状态。

shared/access.js 管理 Cookie、IndexedDB 独立上下文与 Web Locks。shared/requests.js 共用 HTTP、冻结请求及回执检查，页面协调器从持久化开始持有原写入锁。shared/conflicts.js 通过所属协调器保存和应用决定。shared/sync.js 验证整页并持久保存快照与 next_cursor，再确认该页。确认响应丢失时，先核对已保存位置，再续读。日程和记账分别保有自己的状态、编辑票据和界面锁定。恢复及确认规则见[认证与冲突合同](26-owner-access-sync-design.md)。

## 统一工作区 UI

首页和五领域页面共用 `web/shared/workspace.css` 与 `shell.js`，以本地托管的 **Basecoat 1.1.0** 预编译 CSS 为组件基础。页面依次加载 Basecoat、共享工作区、领域样式；领域文件负责自己的布局和业务交互，共享层负责设计变量、基础控件、侧栏、顶部工具区、明暗主题与手机导航。Tabler 仅用于工作区布局参考，不加载另一套组件样式。许可保留在 `licenses/basecoat-1.1.0.txt`。原生标签页、`details` 与 `dialog` 承担交互，不引入 Basecoat 全量 JavaScript、远程字体、运行时 CDN、浏览器 Tailwind 编译或新增 Python／Node 依赖。

日程通过内部标签页组织日历、待办、项目／时期和提醒，重复事件及重复待办仍使用各自领域入口；记账分为流水、账户、周期账单与预算汇总。邮件以邮箱／文件夹、邮件列表、阅读区组成桌面工作区，窄屏按层级切换，写信使用独立编辑窗口。资料保留列表与阅读区、手机返回列表和独立编辑器。密码库以锁定／解锁、条目搜索列表与原生编辑窗口组织操作。共享的 `data-workspace-tabs`、`data-workspace-tab`、`data-workspace-panel` 只管理可见性与键盘导航；`revealPanel()` 展开深链、编辑或草稿所在区域，不重新解释领域对象。

日常连接状态在顶部简短显示，重新接入、导出保留操作、恢复基线、本机草稿及通用冲突入口集中在状态详情；异常和离线提示仍须可见。状态详情区分本机草稿、服务器已确认数据的副本与尚待核对的提交，副本保存时间不冒充最近联网时间。各域原有会话与提交锁、异步结果票据、未知结果重试和冲突决定继续由其协调器管理。折叠或切换视图不清空浏览器数据，不把草稿变成提交队列；密码库的内存密钥、锁定清除和密文草稿边界保持在 `web/vault/`。

`shared/preferences.js` 只提供容错的本机偏好读写；日程和记账的显式页签选择由 shell 保留，程序展开和深链不会改写偏好。领域分别校验日程视图／相对筛选／有效项目和记账账户币种；绝对日期、金额及备注不进入偏好。`time/todos/quick.js` 使用查看版本调用既有完整待办或重复发生项命令，`finance/entry-defaults.js` 仅准备可核对的新表单，写入仍由正式提交路径决定。新增资源沿用同一清单及哈希，无数据库迁移。

首页 `web/home/dashboard.js` 读取现有 `/todos` 今日截止／计划查询，并显示相关未物化重复实例；最近记录来自首页已验证同步快照中的记账流水，按更新时间取最近五笔，复用记账金额格式化并显示原币种。工作台只组合已有权威的展示，不持久化第二份统计源，也不执行完成待办、生成交易或发送邮件。快捷新建在目标领域会话就绪后打开原编辑入口，提交仍需明确操作；全局搜索继续使用原 `/search` 与具体对象深链。

共享 CSS／JS 登记在 `core/http/assets.rs`，新增首页资源登记在 `app/assets.rs`，领域资源登记在对应 Rust `page.rs`。`app/assets.rs` 的同一资源集合同时生成路由与 Service Worker 清单，并将文件路径、内容、Worker 源码及安全响应头纳入构建哈希。资源变化会自动产生新的离线壳版本，不需要手改缓存版本号，也不能只添加 HTML 引用而漏登资源表。升级仍按完整静态清单核验和用户确认流程执行；不改变 IndexedDB、认证、同步或业务持久格式。

## 页面、验收与后续入口

页面由当前二进制内置，访问会话用 HttpOnly Cookie，同源正式接口、无运行时 CDN；Service Worker 仅缓存哈希核验的静态壳，独立本机草稿保存在 IndexedDB。月/周/议程、待办、单次/整组等业务入口保持。冲突候选与决定服务端持久保存，网络/500 的冻结原请求另在本地持久保存；两者与未发送草稿分开保存。重连不自动发送草稿；详细边界见[网页离线](web-offline.md)。

使用、配置、页面和 API 维护在[运行指南](operations.md)，验证、测试支持及脚本调用关系维护在[开发指南](development.md)。本阶段修复和实测见[工程整理报告](history/28-engineering-consolidation.md)，原领域目录映射与当时的验收见[阶段 23](history/23-domain-organization.md)。产品完成边界维护在[产品范围](01-product-scope.md)。


## 截止分类、显示和资源边界

一次待办筛选在认证事务内仅采样一次 SystemTime，按显式 time_zone 取得今天；响应 reference 返回 as_of、today、time_zone，不采用 OS 本地时区。日期型仅在日期小于今天时逾期；时间点 at<=as_of 且未完成时逾期。今日按显示日期，含同日早已到点的未完成项，故与逾期相交；未来是今天之后；无截止单列。completed 与 due 可组合，已完成永不进入逾期，过去已完成项可在 all+completed 查看。

日期型判断不需要解析午夜；仅日期筛选在跳过午夜的日期仍有效。有时间点候选的 today/future 和日历范围沿用明确的 IANA 午夜缺口/折叠拒绝。范围 [start_date,end_date) 对日期直接比较，时间点使用显示时区的 UTC 左含右不含边界，无截止不投影。新待办排序为显示日期、日期型在前、规范 UTC 时间点、ID BINARY，无截止最后；旧 status-only 列表继续 ID 升序。事件排序保持原合同，页面先列事件再列待办；合计最多 10000 项，超限整体失败。

时间流逝只改变查询投影，不写权威、版本或同步日志。页面每分钟在空闲且可见时更新，返回页面/切换显示时区/手动刷新也更新；编辑期间保留表单与当前分类依据。没有生产改时或故障注入入口。

阶段 8 真实浏览器保持 keep-alive 时复现退出误报，定位到 HTTP 最后连接通知早于 router 状态引用析构。app/runtime.rs 在 HTTP 停止后用阻塞工作线程有界等待最后 Arc 所有者（最多 5 秒），随后正常关闭数据库；超时仍失败，不强制关闭共享连接。本轮保留 10 轮、每轮 8 个真实认证 keep-alive 的退出/重启回归。

## 单一计划、组合筛选与页面性能

计划复用单次定时事件的 UTC 校验，结束严格晚于开始，不施加重复系列时长/次数边界。显示时区日期窗口映射为 Qs/Qe 后，只返回 Ps<Qe 且 Pe>Qs 的计划；跨日仍是一条区间投影，双角色各计一项总量。计划经过不改变完成值、截止或安排状态；清除任一时间字段保留另一字段。

plan=all/today/none 与 status/due 使用 AND；时间维度需明确 IANA 时区，截止与计划共享一次采样的 as_of/today/time_zone。今日计划包括跨午夜与今天已结束的区间，按开始 UTC、结束 UTC、ID BINARY 升序；其他筛选保留原排序。原纯日期判断不强制解析午夜。

页面各端点独立保存原 UTC/本地输入映射和歧义选择；改一个端点只使该端点失效，元数据修改与显示时区不重新解释已确定时间点。500/网络失败冻结完整原请求体、请求键、世代与版本；结果未确认时禁止其他写入。实测发现页面重复构造 Intl 格式化器的卡顿后，仅复用格式化器并缓存单次 render 的展示结果；每次 render 清空缓存，不缓存权威、查询或同步状态，未改变数据库和事务。

## 范围查找与有界系列管理

GET /events 在原 Range 增加只读 categories/q：所选类别与范围及关键词 AND 组合。Search 统一 Rust 与 SQLite 的 ASCII 折叠、字面子串和 Unicode 首尾空白规则，原权威文字不变；单次/待办 SQL 在 LIMIT 前过滤，重复实例在实际重叠、完整例外覆盖后按最终 EventData 匹配。省略新参数保持原响应数组/排序，无静默截断。categories=none 是明确空选择，未知/重复参数、无效百分号或 UTF-8、原始查询串超过 2048 字节均在门禁后拒绝。

GET /event-series 使用 ID BINARY seek 分页（默认 25、最多 100），只返回 ID/version/title/time/rule/exception_count，不展开重复，也不下载所有完整聚合。q 查询 ID 和默认文字，与日历范围完全独立；has_more/next_after 只表示当前读取页，重新查找可取得并发新增于旧游标之前的项目。GET /event-series/{id}/exceptions 按原聚合 256 KiB/256 例外边界返回权威和有限原位置元数据，default_time=null 表示默认 DST 缺口。

POST /event-series/{id}/instances/{position}/restore 走原 mutate 和 series_requests。成功移除该位置例外并 version+1/历史+1；不存在例外以持久 exception_not_found 拒绝，不制造新权威。旧版本/并发、父删除、同键异义、真实 SQL 失败和重放沿用同一合同。页面系列列表与详情在读取最新状态后同步例外数；默认/原/当前时间明确标注公历日期或各自 IANA 编辑时区。

## 记账权威与 schema 12

finance_entries 是记账的有限五种聚合：account、transaction、budget、bill_plan、bill_period；每个 ID 的种类固定。账户、交易、预算和计划删除使用永久 tombstone；处理事实 version=1 永久保留，不开放删除或重开。父账户的币种配置随同一账户版本保存；交易引用币种端点 ID；一笔转账只有一份双端快照。finance_endpoints 是永不重分配的身份注册，finance_postings 是可从交易重建的索引投影，均在同一写事务更新，不是第二份可任意修改的余额权威。当前余额始终由开账与有效交易派生。

`finance/{money,mod,rules}.rs` 持有定点金额、明确模型及纯业务约束。`finance/storage.rs` 负责精确持久 JSON 编解码、行解码和 SQL Book 读取适配；`commands`、只读 `queries.rs` 和历史 `validation.rs` 直接复用这一层，命令继续使用传入的认证事务。`finance/queries.rs` 统一提供账户与余额、交易筛选／流式完整聚合与分类、月预算汇总，以及读取基准与金额响应形状。`validation.rs` 复用相同存储编解码和纯规则重放历史。Book 仅是记账 SQL 视图与历史重放之间的有限读取接口，不是通用实体平台。重放的日末余额用持久前缀极值树，在公历 1–9999 年固定范围内每次改动 O(log 3652059)，临时候选复用旧树，不逐条重新扫描历史日期。SQL 正常写入按受影响端点读取有序分录，精确按日累计，验证最终及每日日末余额。

迁移 11 新增记账当前表、永久端点、分录投影和收据，原子重建 sync_changes，追加 finance_id/finance_data 并保留旧行、序号与收据原文。金额的当前及历史持久 JSON 用 i64 整数单位，API 是精确十进制字符串。该阶段同步协议升至 7。现有普通记账命令仍至多影响一个记账权威，派生表、版本、完整快照、全局 sequence 和收据一起提交。零差额新调整仅保存 sequence=null 的成功收据，记录 reference_sequence 与 as_of，覆盖校验不把它当成历史写入。

格式 1/schema 11 起按 reference_sequence 重放全局时序里的记账状态，成功/冲突/无变更请求均重新应用同一规则，检查当时账户设置、永久身份、起始日期、记账参考日期和余额，再对照历史/current/投影/收据。schema 4–10 的旧结构及操作边界继续严格，schema 11 不接受账单命令或新 kind。

迁移 12 扩展有限 kind 与账期/关联唯一索引，原子重建记账及其引用表，旧数据、全局序号、原请求和收据原文保留。bill_plan 保存规则段，bill_period 仅保存跳过/确认的事实；未处理期按稳定月份键只读推导，不使用日程模块的重复系列作记账权威。`bills/{mod,http}.rs` 负责模型验证、直接月份定位、命令效果和只读页面适配。

手动确认返回两个有序完整快照（交易、账期），在传入的公共认证事务内提交两个连续全局序号；不在领域内另开事务。新账单成功收据增加 changes 数组，统一覆盖逐个序号核对，旧单快照与 null sequence 收据形状不改。严格重放重新求出全部效果，再逐项验证历史；处理事实含原规则信息和首次实际交易，关联交易后续修改/删除不重开账期。新协议 8、两页记账校验和共享模拟终端理解所有五种记账 kind；正常升级保留世代和设备。格式 1 严格支持 schema 4–23，恢复仍为新世代及完整十类型基线。完整业务合同只维护在[记账合同](finance.md)，实测见[周期账单报告](history/22-recurring-bills-delivery.md)。

## 密码库与追加迁移 18

`vault_objects` 只保存一个不可删除加密头和独立版本条目，`vault_requests` 保存规范请求、原收据及执行前水位。`vault` 是一个同步类型，kind 区分 header/item。迁移保留旧历史与收据，协议12要求全流理解密文。Web Crypto 在浏览器封装 DEK、加解密与搜索；服务端只验证有限外壳。普通冲突页与 MCP 只返回元数据，密文比较与新加密决定在 `/vault` 专用入口进行。备份重放复用领域规则，恢复不解密。当前实现与明确限制见[密码库](vault.md)及[安全模型](vault-security.md)。

## 邮件与追加迁移 19

`src/modules/mail/` 与 `/mail` 已实现，已通过必要隔离验收。迁移 19 追加邮件的 11 张表及 `sync_changes.mail_id/mail_data`，不改写迁移 1–18、旧历史或原收据。`mail_objects` 的五种有限 kind 分开保存账户、来源文件夹、来源邮件、本地草稿和操作队列。外部账户加远端 ID 确定来源身份；标签、归档与关联保留在本地部分，来源同步不能覆盖草稿或批量替换数据库。`mail_remote_ids`、搜索索引及游标由同一领域维护，不构成第二份权威。

Graph v1.0、Gmail v1 和 cloud-mail 通过 reqwest 的固定 origin/path 适配，禁代理、重定向及自动网络重试，限制超时、字节、分页和对象总数。Graph／Gmail 使用服务端 OAuth code＋PKCE 和刷新；cloud-mail 使用正式登录与账户选择。Hosted 使用受控 Mox IMAP/WebAPI 与管理入口，Mox 是原件、邮箱状态和 SMTP 队列权威。完整列表／delta 后逐封获取 JSON、正文、可用 MIME 及实际附件字节，分别用短事务保存，完整成功后才提交稳定游标。来源缺失保留副本并标记 remote_missing。Graph／Gmail 远端草稿复用和版本核对不能提供跨系统 CAS；来源竞争明确进入 conflict。

`mail_requests` 记录用户操作，`mail_effect_receipts` 记录外部观察；远端网络调用不占数据库写事务。队列需要明确 queue 和 execute，send claim 先持久保存，再发请求。accepted 只表示服务接受；响应丢失或进程中断为 unknown，重启不自动发送。核对、明确解决及另建重发受领域规则约束，普通同步／冲突入口不能绕过执行入口。

`mail_blobs` 保存 SHA-256 定址的实际字节，每项最多 32 MiB；快照引用完整原始 JSON、MIME、正文和附件。备份验证全部 BLOB 长度／摘要和引用，按 reference_sequence 合并重放用户请求与外部效果，核对连续历史、原收据及当前状态，并验证来源映射、游标、草稿链接和发送声明。凭据与授权私有状态是 AES-256-GCM 信封；独立 32 字节服务器密钥只来自受限文件，不进入数据库、同步或备份。无密钥可检验信封结构及关联，不能验证 AEAD 标签或解密凭据；恢复原连接须另行提供对应密钥。

邮件只读查询统一由 `queries.rs` 承担：账户、文件夹、草稿及操作仍按稳定 Hub ID 的 BINARY 顺序 seek；来源邮件对完整筛选结果选择精确时间最新的一页，只保留至多 limit + 1 个排序键再载入返回摘要（本人发件优先已发时间，其余优先收件时间，缺主时间回退另一值，同时间按 ID、无时间置尾）。分页游标绑定世代、筛选和读取水位，后续消息或账户变化时拒绝拼接旧页，网页和 MCP 均从首页重读。条数与 1 MiB 目标响应预算保持，单个合法超预算对象独占一页；正文 BLOB 仍按需加载。方向判定和别名限制见[邮件合同](mail.md)。

网页共用认证、版本、独立草稿和完整基线，列表与正文使用独立请求票据，刷新列表不作废正在加载的正文；详情切换、身份变化、重置和已知新版本仍使旧结果失效。已读正文按精确版本缓存最近 20 封、合计 8 MiB；离线不能授权、上传附件或发起远端操作。MCP 提供 14 个邮件工具，只通过正式 HTTP，基线保存快照与 BLOB 引用，不下载二进制内容或凭据。配置、能力差异、限制及状态规则以[邮件合同](mail.md)为准。

## Android 工程

源码在 android/；time、finance、material、mail、vault 是五个 application 模块，共享代码仅在 shared library。MainActivity 只设置主题、外壳和本领域入口，领域 ViewModel 管理表单、查询及正式命令，不持有另一领域权威。共享部分按 HTTP、Room/Keystore、页验证/确认、冻结请求、冲突及恢复界面拆分。

运行时不共享数据库、UID、凭据、请求槽、游标或草稿。每包的 Application 仅创建自己的 HubRepository；其 Mutex 串行化该安装身份的同步、认证与命令。Room 的快照/草稿/请求/查询缓存/归档职责独立；完整页和游标先事务落盘，再确认。数据库 schema 1 在源码导出，禁止破坏性迁移；接入世代变化保留原上下文供人工核对。

Windows 构建副本从唯一源码单向生成，Rust 仍在 WSL；SDK、JDK、Gradle 缓存、AVD、开发签名与参考 AccountingApp 隔离。没有新的生产服务器或 Node/Python 运行依赖。环境和脚本见 [Android README](../android/README.md)，领域阅读顺序及矩阵见 [日程/记账](android-time-finance.md)、[资料/邮件](android-mail-material.md)、[密码库](android-vault.md)。
