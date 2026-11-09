# 日历核心业务与轻量可操作页面

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

日期：2026-10-24（Asia/Hong_Kong）。当前：**schema 6 / 同步协议 3 / 备份格式 1**。

## 交付与现场基线

开始时 WSL Project /root/Project 的 main 干净，origin 为 git@github.com:orionvoss/personal-hub.git。fetch --prune / pull --ff-only 后仍为 0699f39e32c4ad79be103c97c854a7d4450e1cd1；没有回退或另建工作副本。在新建 feat/calendar-core 实施。

交付单次定时/全天事件的创建、单项读取、范围查询、完整编辑、改期、类型转换和永久删除；跨午夜、多日、重叠事件均支持。同一服务提供中文月历、周历、所选日议程、事件表单和独立待办区，全部通过正式认证接口读写。

继续单 package、Axum/Tokio、Serde/tracing、rusqlite/SQLite、spawn_blocking；没有独立前端服务器、运行时 CDN、第三方分析、完整离线客户端、Service Worker、后台队列、重复规则、提醒或其他业务领域。阶段 0–5 报告、原迁移 1–5 及本地环境证据保留历史事实。

## 模型与唯一权威来源

| 位置 | 职责 |
|---|---|
| src/time/events.rs | Event/EventData/EventTime、完整状态转换、版本、幂等、查询与事件事务 |
| src/time/events/http.rs | 严格请求类型、路径/查询解析、认证和世代/协议门禁 |
| src/time/dates.rs | 公历日期、RFC3339 时间点、IANA 本地时间解析和范围边界 |
| src/time/page.rs、web/ | 同服务本地页面资源，所有业务数据走正式 HTTP |
| events | 事件唯一权威当前状态：id、version、deleted、data |
| sync_changes | 不可独立写入的历史快照；事件快照列为 event_id/event_data，仍共用全局 sequence |
| event_requests | 事件专用持久幂等命名空间 |
| src/backup/events.rs | 事件业务时间、状态/历史/收据的真实校验 |

data 是严格类型化、校验后规范化的 EventData JSON，由时间领域读写，不是通用文本记录。SQLite 表具有活状态/删除结构约束；两个表达式索引直接从权威 data 中提取时间/日期，随同一 SQL 事务更新，没有第二张独立维护的业务表。

活事件快照：

~~~json
{
  "id": "event-1",
  "version": 1,
  "deleted": false,
  "data": {
    "title": "示例",
    "description": null,
    "location": null,
    "time": {
      "type": "timed",
      "start_at": "2026-10-24T15:30:00.000000000Z",
      "end_at": "2026-10-24T17:30:00.000000000Z",
      "time_zone": "Asia/Hong_Kong"
    }
  }
}
~~~

删除留下 {"id":"event-1","version":2,"deleted":true,"data":null}。普通读取/查询隐藏删除；完整同步仍保留并传播标记，ID 永久保留。重放旧成功只返回历史收据，不执行复活。

原 todos 继续独立权威，业务及接口不改名；待办没有日期，不属于所选日，不自动生成事件。sync_records 仍是原独立测试载体，不转换为待办或事件。三类 ID 可以相同，终端本地键必须为（类型，ID）。

## 文本、日期和时间合同

### 文本与严格输入

- ID/request_id：1–64 个 ASCII 字节，仅字母、数字、下划线、连字符。
- title：1–1024 个 UTF-8 字节，拒绝空白字符串、Rust Unicode 纯空白及 NUL。
- description：可省略/null/空字符串，最多 8192 个 UTF-8 字节，拒绝 NUL。
- location：可省略/null/空字符串，最多 1024 个 UTF-8 字节，拒绝 NUL。
- 文本不裁剪、不规范化、不截断。页面清空可选文本时提交 null。
- 请求对象、data、time 和操作对象均拒绝未知/重复字段及错误类型。两种时间形状不能混用；请求体上限 32 KiB。非法 UTF-8 路径也先做认证/世代检查。

### 定时事件

time 的严格形状：

~~~json
{
  "type": "timed",
  "start_at": "2026-10-24T23:30:00+08:00",
  "end_at": "2026-10-25T01:30:00+08:00",
  "time_zone": "Asia/Hong_Kong"
}
~~~

开始/结束是明确时间点，结束必须严格晚于开始，允许跨午夜、跨年及任意正常重叠。API 需要大写 T 和明确的 Z 或 ±HH:MM；小数秒 0–9 位。拒绝没有偏移、代表未知偏移的 -00:00、闰秒、过量精度及超出 UTC 年 0001–9999 的值。

存储、快照、变更和规范幂等请求统一为 UTC、大写 Z、固定 9 位小数秒，保证纳秒精度与词典顺序一致。不同明确偏移表达同一时间点时规范为同一内容，不静默丢失小数位。

事件时区是已知 IANA 标识，用于解释本地输入和再次编辑；它不重新解释已经明确的 API 时间点，API 偏移不必等于该事件时区的偏移。显示时区独立决定日历投影和查询可见日期；切换显示不修改业务。

使用 chrono 0.4.45（关闭默认功能，仅 std）和 chrono-tz 0.10.4 的随包 IANA 规则。服务器不读取 OS 本地时区，不自行拼接字符串计算时区。依据：[Chrono TimeZone](https://docs.rs/chrono/0.4.45/chrono/offset/trait.TimeZone.html)、[Chrono-TZ](https://docs.rs/chrono-tz/0.10.4/chrono_tz/)。

POST /calendar/resolve-time 处理页面本地时间输入：

~~~json
{"local":"2026-11-01T01:30","time_zone":"America/New_York"}
~~~

local 为 YYYY-MM-DDTHH:MM 或含秒/最多 9 位小数的本地时间。正常返回一个候选；夏令时折叠返回按时间点升序的两个候选：

~~~json
{
  "candidates": [
    {"instant":"2026-11-01T05:30:00.000000000Z","offset_time":"2026-11-01T01:30:00.000000000-04:00"},
    {"instant":"2026-11-01T06:30:00.000000000Z","offset_time":"2026-11-01T01:30:00.000000000-05:00"}
  ]
}
~~~

不存在的本地时间返回 400 nonexistent_local_time；歧义不默认取一个。页面要求明确选择偏移后才保存。编辑时未改动的端点保留原时间点/精度；修改过的端点重新由服务器解析。页面使用浏览器 Intl 的 IANA 能力显示，服务器规则负责输入、保存和查询；需使用支持相关 IANA 名称的现代浏览器。

### 全天事件

严格形状：

~~~json
{"type":"all_day","start_date":"2026-10-24","end_date":"2026-10-27"}
~~~

使用规范 YYYY-MM-DD、公历年 0001–9999；拒绝无效日期和非规范写法。开始包含、结束不包含，结束须晚于开始。上述表示 24、25、26 日；单日为 24 → 25。无 start_at/end_at/time_zone 字段，不存 UTC 零点，显示时区变化不移动日期。

页面明确标注开始/结束日期均“包含”；单日填写同一天，保存时对结束日做公历加一天，回读时减一天。该运算只做日期算术，不借 OS 时区推算日期。页面日期导航以 1900–9998 年为使用范围，范围外明确提示；表单时间/日期仍由服务器按上述值域校验。

## 正式 HTTP

/devices/me 仍仅需设备认证；其他业务、时间解析和 /sync/* 均要求唯一世代头及 X-Personal-Hub-Sync-Protocol: 3。所有业务响应和错误 no-store，401 带 WWW-Authenticate: Bearer。

| 方法/路径 | 严格请求 | 成功 |
|---|---|---|
| POST /events | request_id、id、base_version=0、data | 200，{"event":快照,"sequence":全局序号} |
| GET /events/{id} | 路径 ID | 200，{"event":快照} |
| PUT /events/{id} | request_id、base_version、完整 data | 200，event/sequence |
| DELETE /events/{id} | request_id、base_version | 200，删除 event/sequence |
| GET /events | start_date、end_date、time_zone，均必填 | 200，events 及回显的规范范围/时区 |
| POST /calendar/resolve-time | local、time_zone | 200，candidates；不写业务/收据 |

创建示例：

~~~json
{"request_id":"a-create","id":"event-1","base_version":0,"data":{"title":"示例","time":{"type":"all_day","start_date":"2026-10-24","end_date":"2026-10-25"}}}
~~~

PUT 是完整替换，不做部分补丁。可在同一修改中改标题、可选文本、日期/时间、时区或切换定时/全天，验证通过后整体一次提交；替换整个带类型 time，不残留另一类型字段。删除体例如 {"request_id":"b-delete","base_version":2}。

| 错误 | 语义 |
|---|---|
| 400 invalid_json / invalid_query | JSON/字段/类型/体积或查询形状错误 |
| 400 invalid_event_id / invalid_event_mutation | ID、请求键、基础版本等领域值无效 |
| 400 invalid_event_title / invalid_event_text | 标题或可选文本规则不满足 |
| 400 invalid_date / invalid_date_range | 日期、空/反向/过大查询范围无效 |
| 400 invalid_instant / invalid_local_time / invalid_event_interval | 时间格式或结束不晚于开始 |
| 400 unknown_time_zone / nonexistent_local_time | 未知时区或夏令时缺口 |
| 400 ambiguous_range_boundary | 查询边界的本地午夜不存在或有歧义 |
| 401 unauthorized | 缺失、错误、重复或撤销凭据 |
| 404 event_not_found | 未知或已删 ID |
| 409 version_conflict | current 为冲突时快照或 null，持久缓存 |
| 409 event_deleted | current 为永久删除标记，持久缓存 |
| 409 idempotency_key_reused / version_exhausted | 键换含义或版本耗尽，拒绝 |
| 409 sync_generation_mismatch / sync_protocol_upgrade_required / baseline_required | 历史、协议或恢复基线门禁 |
| 500 internal_error | 不回显输入、SQL、凭据或内部异常；原键重试 |

缺世代为 400 sync_generation_required，无效/重复为 400 invalid_sync_generation。处理优先级：认证与撤销 → 世代 → 协议 → 请求解析/业务校验与基线 → 版本/游标/幂等。坏请求不能利用缓存绕过门禁。

## 日期范围与确定顺序

GET /events?start_date=2026-10-01&end_date=2026-11-01&time_zone=Asia%2FHong_Kong 使用 [start_date,end_date)，允许 1–366 个公历日。未知/重复/缺失参数、无效日期、未知时区、空/反向/过大范围明确拒绝；不接受 limit/offset。

定时范围把两个日期的本地午夜通过 IANA 规则映射为 UTC 边界 Qs/Qe；事件 Es/Ee 满足 Es < Qe 且 Ee > Qs 才返回。不是仅按开始时间判断，跨范围/跨午夜事件可被包含。结束恰好等于 Qs、开始恰好等于 Qe 均排除；纳秒边界精确比较。

如果范围边界午夜处于缺口或折叠，不猜测，返回 ambiguous_range_boundary，调用者需切换显示时区或调整边界。普通纽约夏令时切换日的午夜唯一，23/25 小时日按规则计算，不能当作固定 UTC 24 小时。

全天直接比较日期区间：事件开始 < 查询结束，事件结束 > 查询开始。显示时区不参与全天日期存储或移动。

在单事务快照中完整返回全部重叠事件，不分页、不设置行数上限、不把截断结果伪装完整。顺序为全天先、定时后；全天按 start_date，定时按规范 UTC start_at，最后以 ID BINARY 升序打破平局。标题/地点不影响顺序。月/周视图查询完整可见网格，所选日日议程取该日覆盖项。

## 版本、幂等、删除及统一流

每次写入显式 base_version 和 request_id。创建仅 base_version=0；编辑/删除必须命中当前版本。BEGIN IMMEDIATE 保护读取版本与提交，同版本竞争一胜一冲突，不使用客户端时钟覆盖。

幂等键为（认证 device_id，event 命名空间，request_id）；所有事件方法共用 event_requests，规范请求包含事件 ID、版本及 create/replace/delete 的完整意义。时间点先规范为 UTC，文本/时区标识保留；同键同规范内容返回原 HTTP 状态/快照。同键换 ID、版本、方法/操作或数据为 idempotency_key_reused。跨设备及 record/todo/event 命名空间独立。

新键设置相同完整状态仍 version+1、追加一条变更。成功和版本/删除业务冲突持久缓存；输入/门禁/键复用/耗尽/内部失败不新增收据。500/响应不确定用同键同内容重试。认证/世代/协议/基线始终先于缓存。

事务边界：认证/门禁 → 规范/幂等 → 当前状态/版本 → events → sync_changes → event_requests → COMMIT。任意 SQL 失败同时回滚状态、版本、日志、缓存和 sqlite_sequence。辅助索引由同一 SQL 维护。旧 /sync/push 只能写 sync_records，待办接口只能写 todos，不能改事件。

协议从 2 升为 **3**：/devices/me 返回 sync_protocol=3；/sync/*、/todos、/events 和解析入口统一要求 3。协议 2 不能拉取/确认不完整流，也不能写旧类型。原请求 JSON 和 record/todo 历史收据的序列化形状不重构，仍可严格校验并按原义重放。

新变更：

~~~json
{
  "sequence": 3,
  "entity_type": "event",
  "device_id": "terminal-a",
  "event": {"id":"event-1","version":2,"deleted":true,"data":null}
}
~~~

三类共用 sequence/high_watermark/next_cursor、同一设备确认游标和恢复基线，不过滤事件或拆确认进度。原分页/游标规则不变：after 默认 0、limit 默认 100、1–200；逐页应用并保存全部类型和删除后确认 next_cursor。未知类型停止确认并升级。

正常重启保持世代/确认；恢复产生新世代、撤销旧设备。新设备从零读取/确认恢复基线后写。即使旧游标数值合法或 base_version 碰巧匹配，旧世代仍先被拒绝；旧凭据无法读缓存。同一备份恢复两次为独立历史。

## 迁移 6 与格式 1/schema 4、5、6

只追加 migrations/0006_calendar_events.sql：创建 events、派生表达式索引、event_requests；事务重建 sync_changes，保留每条旧 record/todo 序号、数据、设备及版本，增加互斥的 event_id/event_data 及唯一约束。设备摘要/撤销、世代、确认、旧当前状态、日志和缓存不重置。正常启动无示例事件，重复启动不重跑，未知未来版本拒绝，所有待执行迁移失败整体回滚。

备份格式仍为 1，manifest 与实际 schema 一致。4、5、6 分别用迁移前缀在独立内存库建立精确预期 schema，比较完整表/索引定义，继续 integrity_check、外键、序号、设备进度及原 record/todo 检查。

schema 6 新校验包括：

- 当前和每个事件历史快照的 ID、文本、合法时间类型、UTC 规范值、IANA 时区、真实日期及正向区间。
- 当前状态必须等于最后历史快照；版本从 1 连续递增，全局序号递增；删除只能终结历史，不能从删除开头。
- 每个缓存请求严格解析、规范化后保持原 canonical JSON；成功转换与前一版本、来源设备、对应 event 变更和收据逐项匹配。
- 冲突引用真实保留快照，并与其请求应产生的冲突一致。
- 每个全局变更恰有一个正确命名空间的成功收据，不能跨类型替代；缓存/日志/序号不一致拒绝。

旧备份先按原 schema 4 或 5 严格只读验证，不通过启动原件“迁移后再检查”。check 不改变原件；restore 仅在已验证的同一私有内容上调用正式迁移至 6，再建立新世代和全类型恢复基线，发布前重新完整验证。schema 4 无待办/事件，schema 5 保留待办且事件为空，无自动转换或演示数据。

沿用 SQLite 一致读事务与 Backup API、已提交 WAL、0700/0600、私有内容复用、NOREPLACE 安全发布、显式新目标、拒绝覆盖/符号链接/来源别名/备份内部目标、不原地热恢复、不自动切换服务、失败不创建默认库。路径、I/O、锁、中断和发布竞争的原回归保留。

## 页面认证与在线边界

本地设备命令发放文件，页面只读取用户选择的那一个文件；没有远程登记、所有者初始化或凭据发放。凭据在内存，仅同源 Authorization 请求；fetch 使用 same-origin、禁止重定向、忽略 Cookie。退出/页面关闭清除凭据和数据，不使用浏览器持久存储、Service Worker 或后台重试。

静态资源由当前二进制内置提供，不含业务数据或秘密。CSP 限定脚本、样式、连接同源，禁用外部资源/内联脚本、frame、表单导航与 base；no-store、nosniff、no-referrer。用户文本只用 textContent 或表单 value，不插入 HTML。

恢复基线必须显式点击建立，处理全部类型/删除快照后确认；状态只服务当前在线页面，不能将其宣称为可靠离线数据库。页面日常业务直接读取权威 API，不维护可离线编辑的本地副本。协议/世代/认证错误给出指引，清除连接，不自动刷新旧请求世代。

网络/500 保存失败冻结原请求，可在弹窗内或页面直接重试。期间禁止新增写入；输入解析期间也防止重复提交。冲突保留表单，明确载入新版本后再编辑。关闭页面会丢弃内存待确认请求，重新连接需先核对服务器状态。页面遇到超过 JavaScript 精确整数范围的版本/序号明确停止，服务器仍保持 i64 合同。

## 构建、验证与实际结果

完整 Windows/WSL 构建、授权、启动、页面和备份命令见 [README](../../README.md)。沿用现有 Windows → WSL Project /root/Project/scripts/dev-env.sh，无工具链重装或全局配置修改。

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

完整入口已从新的 Windows PowerShell 执行进程、C:\Windows\Temp 工作目录运行，于 **2026-10-24 19:32:24 UTC+08:00** 开始（脚本记录 11:32:24Z），退出 0。本地 logs/phase6-acceptance-20261024.log 被忽略，不上传。

安全输出摘录：

~~~text
33 passed; 0 failed; 0 ignored
37 passed; 0 failed; 0 ignored
PASS calendar WAL snapshot: 52 actual overlapping HTTP writes, 4 complete event transactions/receipts
PASS calendar restart: real PID 29452 -> 32502
PASS calendar restore: three-type baselines; new history retained across PID 34483 -> 36649
server-check=passed; test services stopped; temporary databases/side files removed on exit
~~~

本轮实际通过 **33 单元 + 37 真实进程/HTTP 测试**，阶段 1–5 的原 25 项集成测试保留；只将模拟终端能力和协议/当前 schema 断言更新到 3/6，没有删除测试、过滤 event 或拆分确认。测试数据/凭据均在独立临时目录，curl 显式 --noproxy '*'。

| 验证 | 实测 |
|---|---|
| fmt / Clippy / test / build | fmt、全目标 --locked -D warnings、70 项测试、实际构建/启动通过 |
| 业务 | 创建/单项/范围/修改/改期/转换/删除、多事件独立、重叠、永久删除、待办回归 |
| 时间/查询 | UTC 偏移/纳秒、跨午夜/月年/闰日、无效日期、零/反区间、DST 缺口/折叠、全天不漂移、重叠/紧邻边界/稳定顺序 |
| 输入/安全 | Unicode 和字节边界、NUL/空白、字段/类型/路径/ID；认证→世代→协议优先级，旧协议/撤销/缓存绕过拒绝 |
| 三类型两端 | A 创建、B 拉取；B 改期、A 拉取；继续编辑/转换/冲突/重试/删除；相同 ID/键的 record/todo/event 隔离 |
| 原子性 | 并发同键一次；同版本一胜一冲突；临时库真实 SQL ABORT 在状态/日志后发生，独立连接逐表核对缓存/版本/序号全回滚，原键重试成功 |
| 正常重启 | 实际停止旧进程并启动新 PID，世代、事件/删除、成功/冲突收据、撤销、确认保留 |
| 在线备份 | 实际事件 HTTP 写与备份命令重叠；WAL-only 修改进入快照，普通主文件副本缺少该修改；独立核对每条事件及收据，之后写入排除 |
| 当前恢复 | 真实新进程运行新路径；两次恢复独立历史，旧凭据/世代/匹配版本/旧游标均拒绝；重新授权 A/B，从零重建三类型/删除基线并继续事件业务 |
| 恢复后重启 | 新历史、成功/冲突/删除缓存和确认跨新 PID 保留；再备份可校验 |
| schema 4/5 | 运行时生成完整旧夹具，原件字节不变；严格检查、私有恢复升级、空事件基线；schema 5 不一致业务仍拒绝 |
| 迁移失败 | v5→6 在日志重建后的真实冲突全回滚；v4→5→6 第二步失败整体回滚到 v4；旧行/设备/世代/收据/版本/schema/字节保持 |
| 损坏拒绝 | 当前事件时间/时区/日期/两套字段、当前/历史、缺/重复/错误设备收据、请求/响应/冲突、索引/表/序号、未来版本拒绝，即使重算正确摘要 |
| 阶段 1–5 回归 | 配置/路径/健康精确响应/监听/SIGINT、旧升级、原 SQL 故障、I/O/锁/中断及安全发布竞争均保留 |

### 浏览器实测

实际用内置浏览器打开由构建后二进制提供的页面，选择临时授权文件；没有使用静态源码或仅 API 来替代页面验收。

| 操作 | 实测 |
|---|---|
| 月/周/日议程 | 显示真实业务数据；日期选择、今天、上一/下一周期可用 |
| 事件 | 普通定时、跨午夜、多日/单日全天、重叠创建；详情、标题/时间/日期修改和改期；定时及全天删除，刷新结果保持 |
| 文字安全 | 含 HTML/img/onerror 的测试标题按文本显示，DOM 没有生成注入图片；地点/描述按文本展示 |
| 待办 | 新建、Enter 改标题、完成/取消完成、二次确认删除、刷新 |
| 时区/DST | 香港/纽约显示切换，全天原日期保持；纽约 2026-03-08 02:30 缺口报错；2026-11-01 01:30 显式选择 -05:00 后保存/回读 |
| 错误/冲突 | 纯空白标题报错并保留表单；授权 B 真 HTTP 修改后 A 保存产生版本冲突，可载入最新 |
| 保存失败 | 临时库真实触发器造成 500；原请求冻结；去掉触发器后弹窗内直接重试成功，无额外版本 |
| 窄窗口/键盘 | 390 像素布局，页面无整体横向溢出；周历键盘横滚至约 371 像素；议程/表单/待办可操作；Enter 打开、Tab 聚焦、Escape 关闭 |
| 凭据退出/失效 | 明确退出后控件禁用、凭据选择为空、数据清除；本机撤销后刷新显示重新授权指引并退出 |
| 恢复页面 | 实际备份/新目录恢复/新进程；新授权设备先禁止保存，点击从零建立混合类型基线，再创建单日全天成功 |
| 隔离/清理 | 全部无敏感夹具；截图不含凭据；三个临时浏览器服务、数据库/侧文件/备份/凭据已停止清理，默认 data 未创建 |

无敏感截图仅保留在本地可视化目录，不提交 Git。可重复浏览器夹具：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/calendar-browser-fixture.sh
~~~

它构建正常服务，用 0700 的独立 /tmp/personal-hub-calendar-browser.*、0600 的 A.header/B.header 启动 127.0.0.1:3307。按输出目录选择凭据，通过页面创建上述夹具；可在另一进程针对同一临时 DB 用 B.header 做竞争或撤销。Ctrl+C 仅停止自己的服务并删除自建目录，不读取默认库、不保留凭据。页面访问地址随所选监听端口；正式默认地址是 http://127.0.0.1:3000/calendar。

## 依赖、环境与交付边界

Cargo 仅新增 chrono、chrono-tz 和必要的 autocfg、num-traits、phf、phf_shared、siphasher，7 项新增；原 package/version/checksum 保持。没有新增前端包管理器或 JavaScript 运行依赖。

无系统包/工具链安装升级，无全局 Git/SSH/代理/镜像/systemd/网络修改；未访问或修改 AccountingApp、cloud-mail。环境专用文档、阶段 0 报告和原始证据不上传。Git 依照 [工作流](../10-git-workflow.md) 审核源码/页面/迁移/锁文件/脚本/正式文档后提交任务分支，再快进 main，独立核对远端完整 SHA。

必要功能与验收没有遗留阻塞。边界：单所有者/单节点/串行 SQLite、范围全量返回、历史/收据永久保留、现代浏览器/在线页面、人工处理冲突；无重复/提醒/离线队列/其他领域/外部日历/TLS 部署/历史压缩。进程、事务、WAL 和 I/O 验证不构成断电或硬件故障证明。
