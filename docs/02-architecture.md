# 架构与模块边界

## 当前实现

一个所有者，一把访问密钥，多个独立且同权的会话。浏览器共享 Cookie，MCP 使用自己的会话。所有客户端通过同一业务 API 访问同一份数据。

Rust 模块化单体使用 Axum、Tokio 和 rusqlite。四个业务模块共享一个 SQLite 主库。探针采集与机器凭据保持隔离。仅在自建域名邮箱时使用 Mox 处理入站。
网页入口由 `core/identity/entry.rs` 控制（22 位无填充 Base64URL 邀请凭证、180 天滑动授权），业务鉴权在原事务中复查会话有效性。Caddy 在同一回环服务前分隔工作台与 Agent，单机与双机模板见[HTTPS 入口](deployment.md#https-入口)。



~~~text
src/
  main.rs                  # 进程入口与命令行参数分派
  app/                     # 命令分流、生命周期、路由组装与统一静态资源表
    maintenance.rs         # 本机只读检查、存储统计、无引用上传回收
    mod.rs                 # 应用启动、路由组装与公共状态
    assets.rs              # 首页、共享与四领域资源清单及离线 Shell manifest
    runtime.rs             # 服务生命周期、单连接准入、SIGINT/SIGTERM 停机与阻塞排空
  mcp/                     # stdio/工具 Schema、固定 HTTP、基线、私有日志及写入协调
    mod.rs, config.rs      # MCP 命令入口、协议周期与配置校验
    client.rs, session.rs  # 受限 HTTPS/回环 HTTP 客户端与串行会话
    state.rs, baseline.rs  # 冻结操作日志、流式校验、分类型全量基线拉取与核对
    writes.rs              # 在线命令准备、局部更新与版本检查
    private_fs.rs          # 私有状态目录与原子替换；private_fs/{unix,windows}.rs 平台实现
    schema/                # mod.rs 公共工具与分派；{time,finance,mail,material}.rs 领域工具合同
  core/
    config.rs              # 服务配置、PUBLIC/AGENT 源解析与进程级缓存
    dates.rs               # 严格日期/IANA/DST 与时间戳解析工具
    secrets.rs             # 共享私有密钥文件读写与 SealedBox（AES-256-GCM）
    identity/              # mod.rs 会话上下文；entry.rs 邀请与滑动入口；auth.rs 会话密钥；http.rs 登录；owner.rs 本机命令
    storage/               # 单连接 worker、初始 Schema、启动检查
    http/                  # mod.rs 固定错误/Reply/查询串校验/响应头；assets.rs 公共静态资源、ETag 与安全头
    sync/                  # 对象适配、世代和协议检查、变化分页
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
    material/              # 笔记/文件/书签、不可变 BLOB、历史核对与页面；mod、validation、http、page
    mail/                  # mod、config、secrets、storage、effects、rules、commands、queries、oauth、hosted_auth、http、page
      driver/              # 同步、动作分派与来源驱动：mod、actions、sync、gmail、hosted
      providers/           # 来源协议与 MIME：mod、cloud、gmail、graph、hosted、hosted_imap、mime
      validation/          # mod、private、tests 邮件历史与 BLOB/搜索核对
    probe/                 # 独立监控模块：page、storage、ingest、secrets、ip_quality/、runtime/、http/、queries/
migrations/initial.sql     # 版本 30 基线，随后执行 031.sql 等增量脚本
web/
  calendar.js, finance.js   # 旧脚本 URL 的两行模块启动入口
  domains.js               # 变化校验、离线读取、引用
  finance-snapshot.js      # 旧资源 URL 的显式导出兼容入口
  time/                    # 日历视图、事件、系列、会话及时间显示；todos/ 为待办编辑/显示/时段
    calendar-view.js       # 接收当前状态并渲染；calendar.js 保留请求、导航和票据
    styles/source/         # 按职责维护样式片段，编译期拼成一个 CSS 响应
    templates/source/      # 页面主体与各编辑对话框，编译期拼成原 HTML 响应
  finance/                 # 页面/样式、账户、交易、预算、会话、统一模态框
    bills/                 # 计划管理、账期处理与分页
  material/                # 三类资料编辑及文件上传下载
  home/                    # 实际工作台、四模块入口与有限全局搜索
    dashboard.js           # 现有待办查询与最近五笔记账查询的只读展示
  mail/                    # 连接、收信记录、阅读、本地整理和正文缓存
  probe/                   # 探针面板：page.js、tasks.js、detail.js、detail-checks.js、settings.js 等
  shared/                  # DOM、全站访问门、持久上下文、未确认请求、模块缓存与静态壳（无领域硬编码）
    basecoat-1.1.0.min.css # 锁定版本的预编译组件样式，本地内置；许可在 licenses/
    workspace.css          # 共享深色设计变量、控件、侧栏和顶栏
    shell.js               # 公共导航、状态详情、标签页与可见区域展开；不拥有领域写入
    preferences.js         # 可选本机界面/录入偏好；不保存业务正文、凭据或写请求
tests/device_sync.rs       # 单一进程/HTTP 测试二进制的模块入口
tests/device_sync/
  mcp/                     # mod、account、domains、finance、recovery、time
  core/                    # mod、assets、backup_{baselines,io}、identity_sync、install、module_sync、owner_access、reconciliation、search、startup
  time/                    # mod、calendar、events、projects、recurrence、recurrence_recovery、todo_series 及 todos/{mod,deadlines,execution,planning,recovery}
  finance/                 # mod、entries、recovery、bills、bills_recovery
  material.rs              # 笔记/文件/书签、分页及实际字节恢复
  mail/                    # mod、providers、gmail、hosted、hosted_resources
tests/support/             # mod、backup、http、mcp、process、replica、ui_browser_seed 及 mail_provider/{mod,providers}
examples/resource-baseline/ # 可选 Rust 资源测量；参数、私有夹具、HTTP、样本与统计分离
probe-core/                # 共享采集、协议、TCPing 与服务检测（services/{mod,rules}.rs）
agent/                     # 轻量远程采集 Agent（spool.rs、transport.rs、runner.rs）
deploy/dual-vps/           # 双机（A 中转 + B 主控）WireGuard、nftables、Caddy 与 systemd 模板
~~~

`mod.rs` 主要声明模块、必要导出和简短组装，具体规则留在职责明确的子文件。没有通用实体平台、trait 注册表、空业务模块或插件运行时。自建 Mox 负责 SMTP 入站、回环 IMAP 与原件保存，Hub 持有业务权威。

## 文件组织与阅读顺序

从 `src/app/mod.rs` 看服务组装，再进入对应 `src/modules/<领域>/` 的入口、HTTP、规则和存储；网页在同名 `web/<领域>/`，真实进程场景在同名 `tests/device_sync/`。日程的时期、项目、子任务和重复待办均留在 `time` 内；MCP 是薄适配层，不保存第二份领域权威，其工具合同和请求准备同样按四领域归类。

依赖严格单向：通用认证、存储、HTTP、日期解析、同步、搜索、备份协调放在 `src/core/`（不导入具体业务领域，通过编译期静态适配描述介入各领域）；共享网页访问状态、请求和 DOM 工具放在 `web/shared/`（不导入业务目录或硬编码领域路由），由 `web/domains.js` 静态组装四领域前端适配；测试夹具放在 `tests/support/`。同级领域间不直接横向导入，跨模块的固定查询／一致性适配由 `core` 中明确命名的静态适配接口协调。

单个文件尽量承担所属模块的一项完整职责或完整业务流，避免过碎子目录跳转或将整个模块塞进单个大文件。入口文件负责组装和导出，领域特有规则留在领域内部，不为了缩短文件放入公共工具。测试按行为分类，共用夹具只保留一份，完整业务场景不拆碎断言。网页 HTML/CSS 片段可在 Rust 编译期拼接，保持原 URL、内容顺序和请求数；JavaScript 使用原生 ES 模块，无前端构建服务或运行时依赖。

## MCP 适配边界

MCP 通过 stdio 提供工具。读取和命令调用同一 HTTP 服务，更新局部字段时先取当前值并核对版本。请求在发出前写入私有日志，结果不明时重试原文。分页缓存是可选能力。

## 数据权威和依赖方向

身份验证、会话撤销、登录凭据派生及私人入口在 `core/identity` 中实现。具体行为见[认证与数据写入](26-owner-access-sync-design.md)。

`EntityAdapter` 描述对象类型、所属模块、变化列和回执表。`sync::Module` 用于数据分类和查询，与登录凭据无关。领域负责判定冲突和记录回执，通用层仅负责分页。

日程权威分离：`todos`、`events` 分别保持普通待办和单次事件权威；`calendar_series` 保存重复事件聚合（默认事件、规则及按零基 `position` 排序的独立例外，显示 ID 为 `s:<系列 ID>:<position>`），未修改实例按规则重建，单次修改/取消保存完整 `EventData` 或取消状态，整组删除为父系列永久墓碑并隐藏全部子实例。待办截止（`todos.deadline`）和主执行时段（`todos.plan`）以及扩展时段、完成时刻、来源引用共用同一待办版本、请求命名空间与全局历史；`GET /events` 直接返回同一 `todo` 快照投影，不建立第二套权威。项目／时期保存在 `time_projects`，任务关系保存在 `todos.relations`，与标题、计划、截止和完成共用 `todo` 版本。

`app` 只组装；HTTP handler 进入公共认证事务与世代/协议门禁后调用领域规则、查询或写入，领域 `rules` 不执行 SQL，`commands` 不新开事务。

## 时间和整组编辑合同

单次事件与定时待办使用明确偏移时间点（规范到 UTC 纳秒）及用于输入/显示的 IANA 时区，拒绝本地不存在的夏令时缺口，歧义时间由页面明确选偏移；关键节点可保存单一日期或带时区的时刻，全天事件保留半开日期区间，全天任务只记计划日期。

重复事件按系列事件时区的本地日期/时刻推导开始时刻，持续时间取起始两点的精确经过时长（全天按日期天数延续）。未来缺口跳过该位置并计次，折叠取较早时间点，月末/闰日取目标月最后一天，不累积漂移；`until` 包含系列本地开始日期，服务器不使用 OS 本地时区。

无例外时整组可改规则和时间；存在任何单次修改或取消后，规则及完整时间字段锁定，整组只能改标题/描述/地点，原例外完整保留。冲突变更以持久 409 拒绝；显式恢复移除对应 `position` 的例外，全部例外移除后才解除锁定。

范围查询按活动的实际区间重叠或节点落入半开窗口匹配。日期类排在时刻类前，同类按发生日期或时刻、完整 ID 的 BINARY 顺序排列。窗口 1–366 天，已选事件时最多展开 1,000 活系列、检查 50,000 候选/例外；所选类别匹配结果最多 10,000 合并项，超限整体失败。每系列二分定位后有限展开，不从极早起点逐日扫描。

## 事务、版本与备份

业务命令在同一事务内完成授权、版本校验、写入与幂等回执。更新或删除冲突返回 409，用户核对后通过普通接口提交新请求。客户端在保存完整页后自行推进游标。服务端保留变化记录及必要业务审计，不维护客户端进度。

`migrations/initial.sql` 定义主库基线（schema 30）。在立即写事务中校验原结构，逐版执行增量脚本、更新版本号、与内存新库比较结构，任一步失败均回滚。主库启用 WAL 和 FULL 同步。需要刷新活跃时间或续期的读取会释放旧快照，在立即事务内重新鉴权后执行操作。变化协议 16 在裁剪后附带 compacted_through。备份格式 1 支持版本 30 到当前版本，恢复到新路径，变更世代并撤销会话。恢复后重新登录，不跨世代重放待核对请求。

## 页面模块、统一工作区与优雅停机

`/assets/calendar.js`、`/assets/finance.js` 仅启动所属领域的 `page.js`；各页面通过工厂组装功能，不把状态放入全局对象。新版工作台前端工程位于 `frontend/`（TypeScript + React + Vite + Tailwind CSS，产物输出到忽略目录 `frontend/dist/`，经 `build.rs` 在编译期以 `include_str!` 嵌入 Rust 二进制，静态资源位于 `/assets/app/*`），已接管 `/` 工作台首页与 `/materials` 资料模块（支持无刷新切换与按模块隔离的同步上下文）；线上运行期零 Node.js 依赖。其余四个未迁移模块（`/calendar`、`/finance`、`/mail`、`/probe`）与独立登录/邀请门禁页（`/login`、`/invite`）继续沿用原实现，过渡期通过完整页面跳转访问。未迁移的日程、记账、邮件及探针各自在 `src/modules/*/page.rs` 维护一份 `ASSETS` 清单，与 `core/http/assets.rs`（`SHARED_ASSETS`）、`build.rs` 生成的 `FRONTEND_ASSETS` 及 `src/app/assets.rs`（`HOME_ASSETS`）共同构成唯一资产源，同时生成 HTTP 路由（统一安全头）和 `/service-worker.js` 的 SHA-256 `SHELL_MANIFEST`。HTML 页面保持 `Cache-Control: no-store`；JS/CSS/Service Worker 返回 `Cache-Control: private, no-cache`、`Vary: Cookie` 与 `ETag` 支持 `304` 协商缓存，浏览器入口授权被撤销后，即使携带 `If-None-Match` 也立即返回 `404`。资源变更自动更新离线壳版本。

工作区使用本地 Basecoat、原生控件和共享外壳。页面保存直接请求领域接口，各模块负责自身表单状态。会话、待核对请求和缓存由共享代码管理。

服务端收到 `SIGINT` 或 `SIGTERM` 后停止接入，允许活跃 HTTP 连接最多 10 秒收尾。SQLite 关闭前异步等待最后一个数据库所有者释放，最多 5 秒。收到释放通知后等待已开始的数据库工作完成，再关闭连接。所有者释放超时会返回错误。

## 日程查询与范围合同

- **待办时间分类**：单次筛选在认证事务内仅采样一次 `SystemTime`，按显式 `time_zone` 计算 `today` 并返回 `as_of`/`today`/`time_zone`（不使用 OS 本地时区）。日期型仅在日期小于 `today` 时逾期；时间点型 `at<=as_of` 且未完成时逾期，已完成永不逾期。无截止单列；`plan`/`due`/`status` 按 AND 组合。待办总查询与 `GET /events`（窗口 1–366 天，支持 `categories` 与 `q`，查询串上限 2048 字节）合计最多返回 10,000 项，超限整体失败；搜索统一 Rust 与 SQLite 的 ASCII 折叠、字面子串与 Unicode 首尾空白规则。
- **系列管理**：`GET /event-series` 按 ID BINARY seek 分页（默认 25、最多 100），只返回聚合摘要不展开实例；`GET /event-series/{id}/exceptions` 按 256 KiB / 256 例外边界返回详情；`POST /event-series/{id}/instances/{position}/restore` 走 `series_requests` 并推进系列版本，无例外时以持久 `exception_not_found` 拒绝。
- **页面显示**：时间流逝不写权威，页面每分钟在空闲可见时刷新分类；各时间端点独立保留原 UTC/本地映射与歧义偏移选择，仅在对应输入变化时失效。

## 记账架构边界

`finance_entries` 承载 `account`、`transaction`、`budget`、`bill_plan`、`bill_period` 五种有限聚合；`finance_endpoints`（永久端点注册）与 `finance_postings`（分录索引投影）同事务更新，当前余额始终由开账与有效交易派生。`finance/{money,mod,rules}.rs` 持有定点 `i64` 金额与纯规则，`finance/storage.rs` 负责 JSON/行编解码与 SQL Book 接口，`queries.rs` 与 `validation.rs` 共用该层（历史日末余额重放使用 1–9999 年固定范围前缀极值树，单次变更 O(log 3652059)）。周期账单未处理期按稳定月份键只读推导，`confirm` 在同一公共认证事务内原子提交交易与账期两条连续全局序号。完整合同见[记账合同](finance.md)。

## 邮件架构边界

`mail_objects` 保存账户、文件夹和邮件。`mail_sync_runs` 记录每个账户的显式收信请求，一次只允许一个运行中请求。Graph 按无失败文件夹即时落盘游标并隔离单封非致命错误，任务结束时在同一事务提交账户状态与任务结果。Gmail 和 Graph 用受控 OAuth 只读 API，Mox 用回环 IMAP 拉取。Hub 使用独立本地已读、标签、归档和关联。网络等待期间释放数据库事务，内容以 SHA-256 不可变 BLOB 保存，邮箱凭据加密保存在服务端。分页绑定世代及筛选条件。网页正文缓存使用绑定回执命名空间和世代的独立 IndexedDB 记录。[邮件合同](mail.md) · [OAuth 说明](mail.md#gmail-与-outlook-oauth-只读授权) · [自建邮箱](selfhost-mail.md)

- `personal-hub`（主服务）与 `personal-hub-agent`（轻量远程采集）在同一 Cargo workspace 内共享 `probe-core/`（`/proc`/`/sys`/`statvfs`、协议、三网 TCPing、16 项服务检测与手动测速）。探针模块在 `src/modules/probe/`、`web/probe/` 与 `deploy/agent/`，数据独立保存于 `probe.sqlite3`，不进入现有业务变化流与主库备份合同（详见[探针](probe.md)）。

## 数据库与读取

database_state 只有一行，记录世代、恢复来源和恢复时的序号。owner_sessions 管理会话。receipt_namespaces 给当前和已恢复世代的回执提供外键，重新登录沿用同一命名空间。各领域在同一个事务内修改权威对象、追加 object_changes 并记录请求及其结果。保留版本快照用于验证历史关系、账单与交易的一致性、文件历史和备份完整性。

网页通过业务查询读取当前视图。四个模块 time、finance、material、mail 各自查询变化。模块变化页带 current=true 时只返回每个对象的最新版本，含删除标记。完整变化页用于显式增量读取和 MCP 可选副本。详见[读写约定](26-owner-access-sync-design.md)。

## 未来原生客户端

未来四个独立 Android 应用各自登录，使用通用 HTTP 业务接口和模块变化分页。各应用自行保存本地数据、待提交操作与游标，原子更新副本与游标，恢复后按世代重新读取。
