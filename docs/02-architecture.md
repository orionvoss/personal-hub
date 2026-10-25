# 架构与模块边界

## 当前实现

Personal Hub 是单个 Cargo package、一个主要进程的 Rust 模块化单体。沿用 Axum/Tokio、Serde/tracing、rusqlite bundled SQLite/Backup API 和 spawn_blocking。当前为 **schema 7、同步协议 4、备份格式 1**；没有新增或升级依赖。

时间领域已交付独立待办、单次日历和基础重复系列及单次例外。2026-10-25 的源码整理仍是历史基线，旧新目录映射保留在[源码组织报告](15-source-organization.md)；本阶段具体合同和实测见[重复事件报告](16-recurring-events.md)。

~~~text
src/
  main.rs
  app/                     # 命令分流、生命周期、路由组装
  core/
    config.rs              # 配置与纯解析
    identity/              # 设备、凭据、本机授权、认证事务、HTTP
    storage/               # 连接、阻塞线程、原子迁移、schema 检查
    http/                  # 固定错误、Reply、缓存与认证响应头
    sync/                  # 协议门禁、record 写入、统一历史/确认、领域快照适配
    backup/                # 命令、清单、快照、安全文件、校验和恢复
      validation/          # record/todo/event/series 的具体一致性适配
  modules/time/
    todos/                 # 独立待办
    events/                # 原单次事件；范围查询组合重复投影
    recurrence/            # model、rules、schedule、queries、commands、http、tests
    dates.rs               # 严格日期、UTC、IANA/DST、查询边界
    text.rs                # 原有共用标题规则
    page.rs                # 同服务页面和静态资源
migrations/                # 保留 1–6，追加 7
web/                       # 原生 HTML/CSS/JavaScript
tests/device_sync/         # 真实进程、HTTP、独立 SQL、备份恢复验收
~~~

mod.rs 仅声明模块与必要导出。没有多 package workspace、通用实体平台、trait 注册表、空业务模块、插件运行时或额外服务。

## 数据权威和依赖方向

todos、events 分别保持原待办和单次事件权威；新增 calendar_series 保存整个重复聚合的当前权威。一个系列包含默认事件、规则和按原位置排序的独立 Exception 记录。实例键为（系列 ID，零基 position）；显示 ID 为 s:<系列 ID>:<position>。未修改实例按规则重建；单次修改/取消必须保存权威例外，查询投影本身不能写入或同步成另一套权威。

每个例外保存完整单次 EventData 或永久取消状态。改期保留 position，查询独立检查所有改期例外的实际区间，排除原位置。整组删除为父系列永久 tombstone，隐藏全部子实例，包括移至远处的例外。历史快照和旧收据保留删除前内容。

app 只组装。时间 HTTP 进入公共认证事务和世代/协议门禁，再调用领域规则、查询或写入。rules 不执行 SQL，commands 不新开事务；schedule 负责直接日期算术、时区和窗口定位，queries 负责行解码、展开及投影。

公共身份、配置、HTTP 和存储连接不读取时间业务模型。core/sync/snapshots.rs 与 core/backup/validation/{todos,events,recurrence}.rs 是显式的有限适配：复用领域快照、校验与状态转换，不复制规则。旧 /sync/push 仍只写 sync_records。

## 时间和整组编辑合同

原单次事件类型和语义保持：明确偏移时间点规范到 UTC 纳秒，IANA 用于本地输入与显示；缺口拒绝，歧义由页面明确选偏移；全天为独立半开日期区间。

重复开始按系列事件时区的本地日期/时刻推导，持续时间为起始两个时间点的精确经过时长；全天按日期天数延续。未来缺口跳过该位置并计次，折叠取较早时间点；起始本身保持调用者明确选择的时间点。月末/闰日取目标月最后一天，不累积漂移。起始计次，取消不补次，until 包含系列本地开始日期。服务器不使用 OS 本地时区。

无例外时整组可改规则和时间，同一 ordinal 仍对应同一身份；缩短结束条件可隐藏尾部位置。存在任何单次修改或取消后，规则及完整 time 均锁定，整组只能改标题/描述/地点；原例外完整保留，不随默认字段再次合并。无法安全保留的变更以持久业务冲突拒绝。

范围查询按实际区间重叠，全天先、实际开始其次、完整 ID BINARY 最后排序。窗口 1–366 天，最多 1000 活系列、10000 合并结果、50000 候选/例外检查；超限明确失败。每系列二分定位后有限展开，不从极早起点逐日扫描。

## 认证、事务、版本与持久历史

每个数据请求在 spawn_blocking 内获取连接锁并 BEGIN IMMEDIATE，顺序为认证/撤销 → 世代 → 协议 → 解析/基线 → 幂等/版本/游标。状态、版本、全局历史、成功/冲突收据与 sqlite_sequence 同事务提交或回滚。

系列和单次操作共用系列 version 与 series_requests 命名空间。任意单次写都推进系列版本，因此整组删除与单次编辑不能部分提交或互相静默覆盖。其他类型的版本和幂等命名空间独立。旧 record/todo/event 持久类型、字段顺序、枚举标签、null 和历史成功/冲突含义均保持。

协议 4 要求客户端处理 record/todo/event/series 四种权威快照和删除标记，四类共用全局 sequence、游标、确认和恢复基线；协议 3 及更早明确拒绝，不能确认遗漏系列的流。series 快照包含完整规则与所有例外，终端无需服务器提前查询某窗口即可重建未来实例。

## 迁移、备份与恢复

迁移 7 增加 calendar_series、series_requests，原子重建统一 sync_changes 以容纳 series_id/series_data，并逐行保留旧全局序号和数据。迁移 1–6 不变；全部待执行版本与 user_version 整体提交，失败整体回滚。

格式 1 严格支持 schema 4/5/6/7，按对应迁移前缀建立精确预期结构。保留完整性、外键、历史、序号及旧业务检查；新增系列规则/例外、每次转换和成功/冲突收据一致性校验。旧原件只读，只有已验证的同一私有恢复副本可升级。

SQLite 一致读事务及 Backup API 包含已提交 WAL；0700/0600、私有准备、NOREPLACE 发布和新路径恢复保持。恢复生成新世代，撤销全部旧设备，新设备从零确认全类型基线；正常重启不换世代。

## 页面、验收与后续入口

页面仍由当前二进制内置，凭据仅在页面内存，同源正式接口，无离线队列、Service Worker、框架或运行时 CDN。月/周/议程展示重复标识，表单明确选择单次或整组；范围加载期间锁定写入，失败回到原范围。版本冲突保留输入，网络/500 保留冻结原请求以重试。

正式验收入口 scripts/check-server.sh；本阶段实际自动化、真实浏览器及清理证据见[重复事件报告](16-recurring-events.md)。阶段 0–6 和源码整理报告保留当时路径与结果，不改写为本阶段事实。最终五领域方向见[产品范围](01-product-scope.md)，本轮未推进提醒、其他领域、完整离线客户端或平台扩展。
