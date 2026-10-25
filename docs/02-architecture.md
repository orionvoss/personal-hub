# 架构与模块边界

## 当前实现

Personal Hub 是 Rust 模块化单体：单个 Cargo package、一个主要服务进程，按应用组装、公共底座和内置业务领域组织。沿用 Axum/Tokio、Serde/tracing、rusqlite bundled SQLite/Backup API 和 spawn_blocking，schema 6、同步协议 3、备份格式 1。

2026-10-25 仅整理源码职责，没有新增业务、依赖、迁移或插件机制。目前实际实现的业务只有时间领域中的独立待办和单次日历事件；未实现的领域没有空目录。完整目录与旧新映射见[源码组织报告](15-source-organization.md)。

~~~text
src/
  main.rs
  app/
    cli.rs                  # 无参数、device、backup 的分流
    runtime.rs              # 日志、配置/DB 生命周期、监听、SIGINT/退出
    routes.rs               # 路由组合、全局请求体限制、健康检查
    routes/tests.rs
  core/
    config.rs               # 环境配置、纯解析；测试在 config/tests.rs
    identity/               # 身份模型、凭据、本机登记/撤销、认证事务、HTTP
    storage/                # 连接工作线程、原子迁移、schema 结构检查、测试
    http/                   # Reply、ApiError、缓存和认证错误响应头
    sync/                   # 协议门禁、旧记录写入、统一历史/确认、快照适配、HTTP
    backup/                 # 本机命令、清单、快照、安全文件发布、验证、恢复、测试
      validation/           # schema/历史总检查和 record/todo/event 收据适配
  modules/
    time/
      todos/                # model、rules、queries、commands、http
      events/               # model、rules、queries、commands、http、tests
      dates.rs              # 严格日期、UTC 时间点、IANA/DST 与范围边界
      dates/tests.rs
      text.rs               # 待办与事件共用的既有标题规则
      page.rs               # 页面和静态资源 HTTP 适配
migrations/                 # 1–6 原样嵌入
web/                        # 原生 HTML/CSS/JavaScript，保持原位
tests/                      # 真实进程、curl、独立 SQL 验收，原样保留
~~~

所有 mod.rs 只声明模块、说明边界并进行必要导出。实现文件默认私有，按调用需要使用 pub(super)、限定祖先可见性或 pub(crate)；没有根目录兼容别名、重复实现或转发服务层。

## 依赖方向

- main → app；app 只选择命令、管理服务生命周期、组合公共与时间 HTTP 路由。
- 时间领域的 HTTP 适配 → 公共认证事务与世代/协议门禁 → 本领域查询或写入。规则读取本领域模型；查询负责行解码与检索；写入负责既有 SQL、历史和幂等收据，不开启第二个事务。
- 配置、公共 HTTP、存储连接/迁移及认证核心不读取时间业务模型。存储仅嵌入既有 SQL 和检查已知版本结构。
- 两处具体整合依赖明确保留：core/sync/snapshots.rs 读取 Todo/Event 历史快照；core/backup/validation/{todos,events}.rs 复用相同模型及 valid/apply/normalize 规则核对历史。其他同步/备份文件不复制时间规则。身份 HTTP 仅从同步协议常量补充 /devices/me 元数据。
- 时间领域不依赖备份实现或同步快照适配器；core/sync 的 records.rs 继续只写过渡 sync_records，不能修改 todos/events。

这是当前三类历史的有限适配，不引入通用实体平台、trait 注册表、动态插件或消息总线。

## 数据权威与时间语义

todos 是待办唯一权威；events 是事件唯一权威，data 是严格校验与规范化的 EventData。事件时间为 UTC 明确时间点加 IANA 事件时区，或独立的半开公历日期区间。事件范围索引由 SQLite 根据权威行派生，没有第二张可独立写入的日历模型。

dates.rs 不使用服务器本地时区，保留明确偏移、纳秒精度、DST 缺口拒绝/歧义候选、日期半开区间与查询边界规则。查询包含全部重叠事件并确定排序；完整替换在一个事务内原子切换事件类型。text.rs 只承接已有共用标题政策，不修改原文。

sync_changes 是不可独立修改的历史快照；todo_requests/event_requests 分别保存领域持久幂等结果。sync_records 仍是独立协议测试载体，_storage_probe 仍仅为内部持久化验收表。正常启动不生成设备或示例数据。

## 门禁、事务与历史兼容

HTTP 数据请求在 spawn_blocking 内获得 SQLite 连接锁和 BEGIN IMMEDIATE，然后认证/检查撤销 → 世代 → 协议 → 解析/基线/版本/游标/缓存，操作成功后提交；错误整体回滚。世代门禁和协议门禁的内部顺序原样保留。

一次领域写入的状态、版本、统一变更日志、成功/冲突收据与序号仍在同一认证事务中提交。rules.rs 不执行 SQL；commands.rs 不拆分事务，不允许永久删除标记复活。设备发放/撤销继续各自原子提交；凭据文件与登记失败清理由 provision.rs 共同维护。

record/todo/event 共用全局序号、确认和恢复基线；协议 3 要求处理全部类型与删除标记。原类型的 Serde 属性、字段顺序、枚举标签、可选字段表达、规范化请求、历史快照与收据形状保留，避免旧请求和旧备份失去持久语义。

## 备份与恢复

core/backup 只供所有者本机命令使用。SQLite Backup API 在固定的一致读事务内包含已提交 WAL 状态；目录 0700、文件 0600，私有准备和 NOREPLACE 安全发布保留。

格式 1 严格接受 schema 4/5/6，以对应迁移前缀建立预期结构并核对历史/收据；check 不迁移或修改原件。restore 使用实际验证的同一私有副本升级，生成新世代并撤销全部旧设备，发布至新路径。新设备从零拉取并确认覆盖全部类型/删除标记的基线；正常重启保持原历史身份。

## 页面和未来领域

同一二进制通过 modules/time/page.rs 和 web/ 提供本机在线月/周/日议程及独立待办区。页面只调用正式 API，凭据仅在内存；没有额外前端服务器、运行时 CDN、浏览器持久凭据或离线队列。本轮只调整嵌入路径，没有修改页面代码或技术栈。

最终产品仍以[产品范围](01-product-scope.md)为准。财务、资料、邮件、密码库应各自维护权威来源；未来日历可查询或关联财务摘要，不能复制真实交易。跨领域读取与写入边界应明确，但没有授权前不预建其他领域、插件运行时、多 crate workspace 或外部基础设施。

## 验证与阅读入口

正式入口为 scripts/check-server.sh：fmt、严格 Clippy、全部单元/进程/HTTP 测试、构建与真实启动回归。新增页面资源状态/类型/内容校验和核对；本轮真实浏览器冒烟和清理见[源码组织报告](15-source-organization.md)。[日历核心](14-calendar-core.md)及更早阶段报告保留当时的实现位置与实测事实，当前文件位置以本文、README 和源码组织报告为准。
