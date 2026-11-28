# 架构与模块边界

## 当前实现

客户端形态：网页聚合五模块，五个原生 Android App 分别对应日程、记账、资料、邮件、密码库，本地数据独立。各端直接复用领域 HTTP 权威和公共认证／恢复合同，不依赖网页 DOM 或 MCP；模块同步合同与操作边界见[客户端合同](native-clients.md)。

Personal Hub 是单个 Cargo package、一个主要服务的 Rust 模块化单体，沿用 Axum/Tokio、Serde/tracing、`rusqlite` bundled SQLite/Backup API 和 `spawn_blocking`。当前合同为 **schema 23、全量同步协议 15、模块同步合同 2、冲突 API 1、备份格式 1**。同一二进制提供 MCP stdio 命令模式，作为已运行服务的受限 HTTP 客户端（`rmcp 3.8.0`、`reqwest 0.13.5`、`jsonschema 0.60.2`）；所有者访问密钥使用 `getrandom` 和 SHA-256，MCP 隐藏输入使用 `rpassword 7.5.4`。邮件凭据使用 `aes-gcm 0.10.3` 加密，接入 Graph、Gmail、cloud-mail 与 Hosted 四种来源，使用 `mail-parser`/`mail-builder` 处理 MIME。

产品模块名称为 **日程、记账、资料、邮件、密码库**。源码目录、路由和持久标识沿用 `time`、`finance`、`material`、`mail`、`vault` 技术名称。日程模块包含独立计划／截止／完成时间的待办、单次及基础重复事件、项目／时期、层次结构、任务主要归属／多关联和子任务（见[日程关系](time-projects.md)、[执行时段](time-execution.md)、[重复待办与提醒](time-recurring-todos.md)）。产品完成边界维护在[产品范围](01-product-scope.md)，历史演进索引见[阶段交付索引](06-phase-one.md)。

~~~text
src/
  main.rs                  # 进程入口与命令行参数分派
  app/                     # 命令分流、生命周期、路由组装与统一静态资源表
    mod.rs                 # 应用启动、路由组装与公共状态
    assets.rs              # 首页、共享与五领域资源清单及离线 Shell manifest
    runtime.rs             # 服务生命周期、单连接准入、SIGINT/SIGTERM 停机与阻塞排空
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
    storage/               # mod.rs 连接准入与错误辅助、schema.rs 检查、migrations.rs 原子迁移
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
migrations/                # 0001–0023 原子迁移脚本（由 src/core/storage/migrations.rs 管理）
web/
  calendar.js, finance.js   # 旧脚本 URL 的两行模块启动入口
  domains.js               # 静态组装五领域同步/冲突/离线/引用适配
  finance-snapshot.js      # 旧资源 URL 的显式导出兼容入口
  time/                    # 日历视图、事件、系列、会话及时间显示；todos/ 为待办编辑/显示/时段
    calendar-view.js       # 接收当前状态并渲染；calendar.js 保留请求、导航和票据
    conflict-data.js       # 日程候选、分组字段、完成/跳过和重建规则
    styles/source/         # 按职责维护样式片段，编译期拼成一个 CSS 响应
    templates/source/      # 页面主体与各编辑对话框，编译期拼成原 HTML 响应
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
    basecoat-1.1.0.min.css # 锁定版本的预编译组件样式，本地内置；许可在 licenses/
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

`mod.rs` 主要声明模块、必要导出和简短组装，具体规则留在职责明确的子文件。没有多 package workspace、通用实体平台、trait 注册表、空业务模块或插件运行时。自建域名邮箱额外运行 Mox，持有 SMTP、IMAP、原件与投递队列；Hub 仍是唯一业务服务。

## 文件组织与阅读顺序

从 `src/app/mod.rs` 看服务组装，再进入对应 `src/modules/<领域>/` 的入口、HTTP、规则和存储；网页在同名 `web/<领域>/`，真实进程场景在同名 `tests/device_sync/`。日程的时期、项目、子任务和重复待办均留在 `time` 内；MCP 是薄适配层，不保存第二份领域权威，其工具合同和请求准备同样按五领域归类。

依赖严格单向：通用认证、存储、HTTP、日期解析、同步、搜索、备份协调放在 `src/core/`（不导入具体业务领域，通过编译期静态适配描述介入各领域）；共享网页访问状态、草稿、请求和 DOM 工具放在 `web/shared/`（不导入业务目录或硬编码领域路由），由 `web/domains.js` 静态组装五领域前端适配；测试夹具放在 `tests/support/`。同级领域间不直接横向导入，跨模块的固定查询／一致性适配由 `core` 中明确命名的静态适配接口协调。网页公共冲突面板只负责比较、显式选择和决定协议，由领域会话传入适配与跳转配置；邮件、资料和密码库仍跳转各自专用页面。

单个文件尽量承担所属模块的一项完整职责或完整业务流，避免过碎子目录跳转或将整个模块塞进单个大文件。入口文件负责组装和导出，领域特有规则留在领域内部，不为了缩短文件放入公共工具。测试按行为分类，共用夹具只保留一份，完整业务场景不拆碎断言。网页 HTML/CSS 片段可在 Rust 编译期拼接，保持原 URL、内容顺序和请求数；JavaScript 使用原生 ES 模块，无前端构建服务或运行时依赖。

## MCP 适配边界

`main.rs` 在 Linux 服务配置之前将 MCP 命令交给 `mcp/mod.rs`；Windows 可构建同一 Cargo package 的本机适配器，服务端运行在 Linux。`mcp/mod.rs` 处理 SDK 生命周期和能力，`schema/mod.rs` 与 `schema/{time,finance,mail,material}.rs` 组装 87 个任务工具（只读配置发现 37 个，含输出 Schema 校验）。`writes.rs` 与 `session.rs` 串行协调所有工具、运行时只读门禁、写前基准检查及有限冲突决定。`client.rs` 固定配置好的 HTTPS origin 或开发回环 HTTP 地址，禁用代理、重定向和自动重试。

`state.rs` 在发送前原子持久保存冻结请求与固定世代，按固定字段顺序以 64 KiB 缓冲流式计算 SHA-256（不复制整份状态），恢复原内存 `integrity` 字段；`private_fs.rs` 及 `private_fs/{unix,windows}.rs` 分别以 Unix 权限/目录同步和 Windows ACL/写穿透替换保障私有状态互斥发布。`baseline.rs` 按十种同步类型、五种记账 kind、五种邮件 kind 和三种资料 kind 逐页校验快照、应用后提交已落盘 cursor；密码库完整网络快照验证后只持久化七字段身份与头元数据，不缓存密文。完整合同见 [MCP 使用](mcp.md)。

## 数据权威和依赖方向

系统只有一个所有者，各端共享同一份逻辑数据。`identity/http.rs` 管理登录标记、Origin、Cookie 和 HTTP 响应，`identity/auth.rs` 校验访问密钥、会话、客户端证明与认证事务，`identity/mod.rs` 维护上下文、范围与期限规则，`identity/owner.rs` 承载本机 `owner` 命令（初始化、旧库转换、轮换与撤销）。`devices` 承载各客户端游标与幂等身份，完整规则见[认证与冲突合同](26-owner-access-sync-design.md)。

`sync/conflicts/` 在正式领域产生持久 409 时保存共同基准、本地候选和冲突时远端；`apply` 再次核对查看版本后在传入事务内调用领域 `EntityAdapter` 执行正式规则。`core/sync/mod.rs`、`core/search/mod.rs` 与 `core/backup/mod.rs` 只定义编译期静态适配描述（`EntityAdapter`、`SearchSource`、`BackupDomain`），在 `modules/mod.rs` 统一汇总；旧 `/sync/push` 仍只写 `sync_records`。

日程权威分离：`todos`、`events` 分别保持普通待办和单次事件权威；`calendar_series` 保存重复事件聚合（默认事件、规则及按零基 `position` 排序的独立例外，显示 ID 为 `s:<系列 ID>:<position>`），未修改实例按规则重建，单次修改/取消保存完整 `EventData` 或取消状态，整组删除为父系列永久墓碑并隐藏全部子实例。待办截止（`todos.deadline`）和主执行时段（`todos.plan`）以及扩展时段、完成时刻、来源引用共用同一待办版本、请求命名空间与全局历史；`GET /events` 直接返回同一 `todo` 快照投影，不建立第二套权威。项目／时期保存在 `time_projects`，任务关系保存在 `todos.relations`，与标题、计划、截止和完成共用 `todo` 版本。

`app` 只组装；HTTP handler 进入公共认证事务与世代/协议门禁后调用领域规则、查询或写入，领域 `rules` 不执行 SQL，`commands` 不新开事务。

## 时间和整组编辑合同

单次事件与定时待办使用明确偏移时间点（规范到 UTC 纳秒）及用于输入/显示的 IANA 时区，拒绝本地不存在的夏令时缺口，歧义时间由页面明确选偏移；全天事件为独立半开日期区间。

重复事件按系列事件时区的本地日期/时刻推导开始时刻，持续时间取起始两点的精确经过时长（全天按日期天数延续）。未来缺口跳过该位置并计次，折叠取较早时间点，月末/闰日取目标月最后一天，不累积漂移；`until` 包含系列本地开始日期，服务器不使用 OS 本地时区。

无例外时整组可改规则和时间；存在任何单次修改或取消后，规则及完整时间字段锁定，整组只能改标题/描述/地点，原例外完整保留。冲突变更以持久 409 拒绝；显式恢复移除对应 `position` 的例外，全部例外移除后才解除锁定。

范围查询按实际区间重叠，按全天先、实际开始其次、完整 ID BINARY 最后排序。窗口 1–366 天，已选事件时最多展开 1,000 活系列、检查 50,000 候选/例外；所选类别匹配结果最多 10,000 合并项，超限整体失败。每系列二分定位后有限展开，不从极早起点逐日扫描。

## 认证、事务、版本与持久历史

每个数据请求先异步等待单连接准入，再进入 `spawn_blocking` 获取连接锁并 `BEGIN IMMEDIATE`，严格按 **认证/撤销 → 世代 → 协议 → 解析/基线 → 幂等/版本/游标** 顺序执行；等待数据库的请求不占用阻塞线程，已开始的数据库工作即使调用方取消也持有准入直至结束。状态、版本、全局历史、成功/冲突收据与 `sqlite_sequence` 同事务提交或回滚。

系列与单次操作共用系列 `version` 与 `series_requests` 命名空间。待办、事件、项目、重复待办、记账、资料、邮件、密码库各自拥有独立的版本与幂等请求表，保留各演进期请求格式与旧收据字节形状（如 Todo 缺省计划/截止以省略字段表达，不重序列化为 `null`）。

全量流协议 15 覆盖 `record`/`todo`/`event`/`series`/`finance`/`project`/`todo_series`/`vault`/`mail`/`material` 十种快照与删除标记（含 `finance` 五种 kind 与 `mail` 五种 kind），共用全局 `sequence`、游标、确认和恢复基线；协议 14 及更早请求明确拒绝。`series` 快照包含完整规则与全部例外；`mail` 快照只引用不可变 BLOB，同步流不含凭据或二进制内容。类别/关键词/窗口仅用于查询，绝不限制统一同步。

## 迁移、备份与恢复

- **原子迁移与不可变历史**：`migrations/0001`–`0023` 与 `user_version` 在单一立即事务内全体提交或回滚，旧迁移、已提交全局历史、原始请求和成功/冲突收据字节保持不变。
- **严格历史重放**：备份格式 1 支持 schema 4–23，使用 SQLite 一致读事务和 Backup API 包含已提交 WAL，在私有 0700/0600 目录校验后以 `NOREPLACE` 原子发布。校验逐阶段核对结构、外键、历史序号、业务约束和各版本规则（如 schema 7–9 拒绝 `restore_instance`、邮件规则 1/2/3 分代校验、记账按 `reference_sequence` 重放、密码库校验密文外壳不解密），并用一次 `UNION ALL` / `GROUP BY` / `EXCEPT` 检查全局成功收据覆盖。
- **恢复与世代隔离**：恢复仅生成到新路径，生成新的 `sync_generation` 并撤销全部旧会话与客户端；全量身份从零确认十类型基线，模块身份仅确认本域基线；正常重启不换世代。
- **模块流与密钥边界**：`devices` 绑定不可变 `sync_scope` 与固定 `baseline_target`，`sync_changes` 建有按模块与序号的表达式索引。模块同步（`/sync/modules/{scope}/changes` 与 `ack`）允许全局序号缺号，每次冻结一页区间（`baseline_seen_cursor=-1` 表示无待确认页），落盘并确认本域基线后解锁写入。所有者密钥转换/轮换推进 `epoch` 并撤销会话与登录限速窗口；Hosted 邮件原件、IMAP 状态和 SMTP 队列归 Mox，Hub 保留副本、草稿、冻结请求及观察回执。

## 页面模块、统一工作区与优雅停机

`/assets/calendar.js`、`/assets/finance.js` 仅启动所属领域的 `page.js`；各页面通过工厂组装功能，不把状态放入全局对象。五领域各自在 `src/modules/*/page.rs` 维护一份 `ASSETS` 清单，与 `core/http/assets.rs`（`SHARED_ASSETS`）和 `src/app/assets.rs`（`HOME_ASSETS`）共同构成唯一资产源，同时生成 HTTP 路由（统一安全头与 `no-store`）和 `/service-worker.js` 的 SHA-256 `SHELL_MANIFEST`。资源变更自动更新离线壳版本。

状态所有权与共享设施：`time` 由 `calendar.js`（视图/筛选）、`events`/`todos`/`projects`/`series`（编辑状态）、`dates.js`（复用的 `Intl` 格式化器与单次 render 展示缓存）和 `time/session.js`（连接/队列/票据）分担；`finance` 由各自领域模块与 `editor.js`、`finance/session.js` 分担。`shared/access.js` 管理 Cookie、IndexedDB 上下文与 Web Locks；`shared/requests.js` 管理 HTTP 请求、500/网络失败冻结与回执校验；`shared/conflicts.js` 通过所属协调器决定并应用；`shared/sync.js` 先落盘快照与游标再确认（确认丢失时先核对已保存位置再续读）。

工作区 UI 以本地 `web/shared/basecoat-1.1.0.min.css`（许可在 `licenses/basecoat-1.1.0.txt`）、`workspace.css` 与 `shell.js` 为基础，原生 `<dialog>`、`<details>` 和 `data-workspace-tabs`/`revealPanel()` 承担交互，零运行时 CDN 或前端构建。顶部状态详情区分本机草稿、服务器同步副本与尚待核对提交；`shared/preferences.js` 仅保存容错的界面/有效对象偏好，绝不入账或存凭据；`web/home/dashboard.js` 只读组合今日待办与最近记账流水。离线边界见[网页离线](web-offline.md)，操作见[运行指南](operations.md)与[开发指南](development.md)。

服务端优雅停机由 `src/app/runtime.rs` 协调：收到 `SIGINT` 或 `SIGTERM` 后停止接入，允许活跃 HTTP 连接最多 10 秒传输收尾（已排空立即继续），随后用阻塞工作线程有界等待最后 `Arc` 所有者释放（最多 5 秒）后再正常关闭 SQLite；超时仍失败，不强行切断共享连接。

## 日程查询与范围合同

- **待办时间分类**：单次筛选在认证事务内仅采样一次 `SystemTime`，按显式 `time_zone` 计算 `today` 并返回 `as_of`/`today`/`time_zone`（不使用 OS 本地时区）。日期型仅在日期小于 `today` 时逾期；时间点型 `at<=as_of` 且未完成时逾期，已完成永不逾期。无截止单列；`plan`/`due`/`status` 按 AND 组合。待办总查询与 `GET /events`（窗口 1–366 天，支持 `categories` 与 `q`，查询串上限 2048 字节）合计最多返回 10,000 项，超限整体失败；搜索统一 Rust 与 SQLite 的 ASCII 折叠、字面子串与 Unicode 首尾空白规则。
- **系列管理**：`GET /event-series` 按 ID BINARY seek 分页（默认 25、最多 100），只返回聚合摘要不展开实例；`GET /event-series/{id}/exceptions` 按 256 KiB / 256 例外边界返回详情；`POST /event-series/{id}/instances/{position}/restore` 走 `series_requests` 并推进系列版本，无例外时以持久 `exception_not_found` 拒绝。
- **页面显示**：时间流逝不写权威，页面每分钟在空闲可见时刷新分类；各时间端点独立保留原 UTC/本地映射与歧义偏移选择，仅在对应输入变化时失效。

## 记账架构边界

`finance_entries` 承载 `account`、`transaction`、`budget`、`bill_plan`、`bill_period` 五种有限聚合；`finance_endpoints`（永久端点注册）与 `finance_postings`（分录索引投影）同事务更新，当前余额始终由开账与有效交易派生。`finance/{money,mod,rules}.rs` 持有定点 `i64` 金额与纯规则，`finance/storage.rs` 负责 JSON/行编解码与 SQL Book 接口，`queries.rs` 与 `validation.rs` 共用该层（历史日末余额重放使用 1–9999 年固定范围前缀极值树，单次变更 O(log 3652059)）。周期账单未处理期按稳定月份键只读推导，`confirm` 在同一公共认证事务内原子提交交易与账期两条连续全局序号。完整合同见[记账合同](finance.md)。

## 密码库架构边界

`vault_objects` 保存不可删除的加密头与独立版本条目，`vault_requests` 保存规范请求与原收据。浏览器使用标准 Web Crypto 派生密钥与加解密，服务端仅验证有限密文外壳，主密码、明文密钥和条目明文永不进入服务端、同步、备份或 MCP。专用冲突入口在 `/vault` 进行密文比对与重新加密。详细安全模型与 API 见[密码库](vault.md)及[安全模型](vault-security.md)。

## 邮件架构边界

`mail_objects` 分五种 kind 保存账户、来源文件夹、来源邮件、本地草稿与操作队列（外部账户与远端 ID 确定来源身份，本地标签/归档/关联与草稿独立保留）。Graph v1.0、Gmail v1 和 cloud-mail 通过 `reqwest` 固定 origin/path 适配（禁代理、重定向、自动重试，受超时/字节/分页/对象上限约束）；Hosted 接入受控 Mox IMAP/WebAPI，Mox 为原件、状态和 SMTP 队列权威。网络请求不占数据库写事务；`mail_send_claims` 先持久落盘再发送，响应丢失或中断进入 `unknown` 且绝不自动重发。`mail_blobs` 存储 SHA-256 不可变字节（单项上限 32 MiB），凭据用独立密钥文件加密保存（不进入同步与备份）。`queries.rs` 对来源邮件按精确时间倒序分页（游标绑定世代与筛选，变更时要求重读），网页按精确版本缓存最近 20 封/8 MiB 正文。详规见[邮件合同](mail.md)、[OAuth 说明](mail-oauth.md)及[自建邮件](selfhost-mail.md)。

## Android 工程

源码在 `android/`；`time`、`finance`、`material`、`mail`、`vault` 是五个 application 模块，共享代码仅在 `shared` library。`MainActivity` 只设置主题、外壳和本领域入口，领域 ViewModel 管理表单、查询及正式命令，不持有另一领域权威。共享部分按 HTTP、Room/Keystore、页验证/确认、冻结请求、冲突及恢复界面拆分。

运行时不共享数据库、UID、凭据、请求槽、游标或草稿。每包的 `Application` 仅创建自己的 `HubRepository`，其 `Mutex` 串行化该安装身份的同步、认证与命令；完整页和游标先事务落盘再确认。Room schema 1 导出在 `android/shared/schemas`，禁止破坏性迁移；接入世代变化保留原上下文供人工核对。Windows 构建副本由独立脚本单向生成，构建、脚本和领域矩阵见 [Android README](../android/README.md) 及[日程/记账](android/time-finance.md)、[资料/邮件](android/mail-material.md)、[邮件来源](android/mail-providers.md)、[密码库](android/vault.md)。
