# Personal Hub

Rust 模块化单体的个人自托管管理系统。最终包含时间、财务、资料、邮件、密码库五个内置领域，并计划支持完整离线终端及联网同步；需求见[产品范围](docs/01-product-scope.md)。

**服务端日历基础能力已完成（2026-10-26）**：单次/基础重复事件、待办计划与截止，以及信息类别组合、当前范围关键词查找、活系列发现、例外查看与显式恢复形成操作闭环。当前为 **schema 10、同步协议 6、备份格式 1**；格式 1/schema 4–10 严格支持。API、兼容、性能、自动化与真实浏览器结果见[日历完成报告](docs/19-calendar-completion.md)，阶段 0–9 及源码整理报告保留历史事实。

提醒和系统通知由最终客户端软件负责，不是当前服务器执行职责或日历基础验收条件。日历交付后，下一个核心领域是财务；下一阶段先只读对照 AccountingApp，再确定 Personal Hub 的实现范围。当前没有实现或接入财务。

沿用单个 Cargo package、Axum/Tokio、Serde/tracing、rusqlite bundled SQLite/Backup API 和 spawn_blocking。页面是当前服务的本机在线入口，不是完整离线客户端。没有新增其他领域、提醒、插件运行时或外部部署平台。正常启动没有示例事件、待办或设备；sync_records 仍是独立测试载体。

## 当前源码结构

2026-10-25 完成职责拆分，随后新增重复事件领域。src 根目录只保留入口和三个目录：

~~~text
src/
  main.rs              # Tokio 入口
  app/                 # 命令分流、生命周期、全局路由
  core/
    config.rs          # 环境配置与纯解析
    identity/          # 设备、凭据、本机管理、认证事务
    storage/           # 连接/阻塞工作线程、迁移、schema 检查
    sync/              # 协议、旧记录写入、统一变更/确认、快照适配
    backup/            # 命令、清单、快照、安全文件、校验、恢复
    http/              # 公共响应与固定错误
  modules/time/
    todos/             # 待办、单一计划/截止、筛选、写入、HTTP
    events/            # 原单次事件；组合范围查询
    recurrence/        # 系列/例外模型、规则、日期展开、查询、写入、HTTP
    dates.rs           # 日期、时间点、IANA/DST
    text.rs            # 时间领域共用标题规则
    page.rs            # 本机页面与静态资源入口
~~~

core/sync/snapshots.rs 与 core/backup/validation/{todos,events,recurrence}.rs 是明确的领域适配点，复用时间领域模型和规则。当前边界见[架构](docs/02-architecture.md)，历史旧新映射见[源码组织报告](docs/15-source-organization.md)。

## 从新 Windows/WSL 进程开始

Windows PowerShell，从任意目录执行：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
wsl.exe -d Project --cd /root/Project -- install -d -m 700 credentials
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device add terminal-a credentials/terminal-a.header
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device add terminal-b credentials/terminal-b.header
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub
~~~

WSL 对应命令：

~~~bash
cd /root/Project
./scripts/dev-env.sh cargo build --locked
install -d -m 700 credentials
./scripts/dev-env.sh target/debug/personal-hub device add terminal-a credentials/terminal-a.header
./scripts/dev-env.sh target/debug/personal-hub device add terminal-b credentials/terminal-b.header
./scripts/dev-env.sh target/debug/personal-hub
~~~

在浏览器打开 [本机日历](http://127.0.0.1:3000/calendar)（根路径 / 也可）。点“选择凭据文件”，选择 Windows 路径 \\wsl$\Project\root\Project\credentials\terminal-a.header；服务和浏览器在同一台机器上使用。若设备 ID 或输出文件已存在，选用新的名称，不能覆盖或复用已撤销 ID。

上述命令用于所有者决定建立的实例。验收只使用独立临时数据库，没有初始化项目默认库或真实所有者。HTTP 没有登记、初始化或发放凭据入口；所有设备属于同一所有者。

凭据仅从用户选定文件读入页面内存，用于同源请求；不显示正文、不放 URL/控制台/日志，也不保存在 localStorage、IndexedDB 或 Cookie。刷新/关闭页面需重新选择；“退出连接”清除内存凭据、数据和待确认请求。凭据文件由所有者保管，不要 cat、提交或用 curl -v / set -x 输出。

撤销设备：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device revoke terminal-b
~~~

撤销提交后的普通请求和缓存重试均为 401。遗失凭据时撤销旧 ID，用新 ID 和新输出路径登记。

## 页面实际操作

- 用“月 / 周”切换视图；“今天”、上一/下一周期或日期选择器导航。点击日期查看该日日议程。窄窗口可横向滚动日历，议程排列在下方。
- “新建事件”选择不重复，或每日/周/月/年及每 N 周期；每周可选多个星期且须包含起始日，结束可选不结束、次数或包含当天的本地日期。定时和全天均可重复。
- 重复实例带 ↻ 标识。详情先选择“仅这一次”或“整个系列”，按钮会明确范围；取消/删除需再次确认。单次改期保持原身份，取消不补次数；整组删除覆盖全部实例和改期例外。
- 起始计入次数，月末/闰日取目标月最后一天；未来 DST 缺口跳过并计次、折叠取较早时间点，定时保持精确经过时长。存在单次例外后，整组只可改标题/描述/地点，规则和时间锁定，所有例外完整保留。
- 单次事件仍支持完整编辑、改期和定时/全天转换；不提供单次事件与系列互转或“这一次及以后”。“管理重复系列”可查找任何活系列，并查看、确认恢复单次修改、改期和取消；全部例外移除后才解除整组时间/规则锁。
- 日历上方勾选事件、待办计划、待办截止后点“应用筛选”，可单选、多选或全部关闭；关键词查当前完整范围的事件标题/描述/地点和待办标题，匹配最终有效内容与实际位置。“清除查找”保留所选类别。当前筛选与空结果有明确显示，独立于下方待办清单 status/due/plan。
- 系列管理每页 25 项，列表查找默认文字和 ID，与日历范围/类别/关键词独立；全部取消或移到窗口外仍可发现。详情按原 position 和系列本地日期标识例外；恢复须再次确认，撤销该位置的完整例外。其他例外保留，永久删除的父系列不能恢复；DST 缺口恢复后可能合法地没有实例。
- 定时事件按“事件时区”输入；“显示时区”独立控制日历和议程显示。默认 Asia/Hong_Kong，可输入已知 IANA 名称后应用。夏令时缺口明确报错，歧义时间必须选较早/较晚偏移。
- 全天表单的开始和结束日期均标为“包含”；单日选择相同日期。保存时把最后一天的次日转换为 API 的排他结束日期。全天日期不随显示时区移动。
- 重叠事件逐项展示，不拒绝、不隐藏；跨日事件在所覆盖的各日可见。页面空闲且可见时每分钟刷新，另一终端修改后也可点“刷新数据”；打开详情会读取最新版本。
- “新建待办”在同一提交中保存标题、一个可选的定时计划和可选截止信息，明确选择“不设置 / 仅日期 / 具体时间”。日历和清单都打开同一待办 ID、版本；编辑时标题、计划、截止和完成状态一次保存，删除须确认。日期型包含截止当天；时间点到点即逾期，IANA 输入复用明确的 DST 缺口/折叠处理。
- 待办清单由服务端按完成状态、截止分类与计划安排使用 AND 组合筛选。今日包含今天已到点的未完成项，故与“逾期”有交集；逾期只含未完成项，未来指今天之后。分类依据的服务器 as_of、今天和显示时区在页面可见；每分钟、回到页面或手动刷新更新，编辑期间保留当前依据。今日计划按真实重叠判断，包括今天较早结束及跨午夜进入今天的区间；未安排只表示计划为空，过去的计划仍保留。没有隐藏改时接口。
- 月/周/议程按所选类别和关键词展示事件、待办计划和截止标记，不受清单筛选影响；日期型保持公历日期，时间点按显示时区归日。完成保留计划与截止；清除计划只移除计划投影，清除截止只移除截止投影，删除则所有入口消失。计划是准备执行的时段，截止是最晚完成信息，二者均不代表实际工时或完成时间。
- 版本冲突保留当前表单，可明确“载入最新版本”再编辑。500/网络失败保留冻结的原请求，点击“重试此原请求”或页面重试按钮；重试完成前不能另发写入。关闭页面会清除未确认请求，重新连接后应先核对服务端状态。
- 恢复后的新设备可查看数据，保存前须点“重建恢复基线”；页面处理并确认全部 record/todo/event/series 类型及删除标记。世代变化或凭据失效会退出并给出重新授权指引，不会替旧请求换世代重发。

## 配置与健康

| 配置/行为 | 当前语义 |
|---|---|
| PERSONAL_HUB_BIND 未设置 | 127.0.0.1:3000 |
| 显式监听 | 数字 IP:端口；IPv6 用 [::1]:3000；端口 0 由 OS 分配 |
| PERSONAL_HUB_DB_PATH 未设置 | 启动目录下 data/personal-hub.sqlite3 |
| 自定义数据库 | 管理命令和服务必须传入同一路径 |
| 相对/含空格路径 | 按启动目录解析，保留完整路径 |
| 正常启动 | 配置 → 打开/迁移数据库 → HTTP；重复启动保持世代、不重跑迁移 |
| 失败/退出 | 无效配置、打开或监听失败退出 1；Ctrl+C 正常退出 0 |
| 配置来源 | 进程环境；不加载 .env，不更改父进程或系统设置 |
| 日志 | 生命周期、路径、版本；不记录业务正文、凭据、认证头或摘要 |

自定义实例：

~~~powershell
$dbPath = '/root/Project/data/selected.sqlite3'
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$dbPath" PERSONAL_HUB_BIND=127.0.0.1:3100 /root/Project/scripts/dev-env.sh target/debug/personal-hub
~~~

此时浏览器访问 http://127.0.0.1:3100/calendar。另一新进程可验证健康：

~~~powershell
wsl.exe -d Project -- curl --noproxy '*' -fsS -i http://127.0.0.1:3000/health
~~~

GET /health 保持 200、application/json、精确 15 字节 {"status":"ok"}，仅表示进程存活。

## 正式业务与同步

先用设备凭据 GET /devices/me，取得并固定 sync_generation；响应含 sync_protocol=6、acknowledged_cursor、baseline_required。所有 /events、/event-series、/calendar/resolve-time、/todos、/sync/* 均需认证和两个唯一请求头：

~~~text
X-Personal-Hub-Generation: <已固定世代>
X-Personal-Hub-Sync-Protocol: 6
~~~

认证/撤销先于世代，世代先于协议、解析、版本、游标和缓存。协议 5 及更早客户端返回 409 sync_protocol_upgrade_required，不能忽略计划权威后确认完整流。全部类型共享全局序号、游标和恢复基线。

| 方法、路径 | 请求 |
|---|---|
| POST /event-series | request_id、id、base_version=0、data、rule |
| GET /event-series | 可选 after/limit/q；ID BINARY 逐页轻量摘要，limit 默认 25、1–100；不受日历窗口限制 |
| GET /event-series/{id}/exceptions | 完整有界系列与原发生位置/默认时间；DST 缺口 default_time=null |
| POST /event-series/{id}/instances/{position}/restore | request_id、系列 base_version；显式撤销该位置例外 |
| GET /event-series/{id} | 完整系列权威，含全部单次状态；已删 404 |
| PUT /event-series/{id} | request_id、系列 base_version、完整 data、rule；自动保留例外 |
| DELETE /event-series/{id} | request_id、系列 base_version；永久删除全部 |
| GET /event-series/{id}/instances/{position} | 稳定位置的单次投影；已取消 404 |
| PUT /event-series/{id}/instances/{position} | request_id、系列 base_version、完整单次 data |
| DELETE /event-series/{id}/instances/{position} | request_id、系列 base_version；只取消该位置 |
| POST /events | request_id、id、base_version=0、data |
| GET /events/{id} | 不存在/已删为 404 event_not_found |
| PUT /events/{id} | request_id、base_version、完整 data（可原子切换类型） |
| DELETE /events/{id} | request_id、base_version |
| GET /events | start_date、end_date、time_zone；半开日期范围 1–366 天；新增可选 categories/q（详见下文）；events 保持事件数组，todos 保持截止投影，todo_plans 为独立计划区间投影 |
| POST /calendar/resolve-time | local、time_zone；返回一个或两个明确偏移候选，缺口拒绝 |
| POST /todos | request_id、id、base_version=0、title；可选 deadline、plan（省略/null 表示无），带计划/截止一次原子创建 |
| GET /todos | 保留 status=all/incomplete/completed、due=all/today/overdue/future/none；新增 plan=all/today/none，使用 due 或 plan 须显式 time_zone，返回同一 reference |
| GET /todos/{id} | 当前完整待办权威；未知或已删除为 404 todo_not_found |
| PUT /todos/{id} | 旧 request_id、base_version、title、completed、deadline（必填，可 null）；保留当前计划，拒绝 plan 字段 |
| PUT /todos/{id}/details | request_id、base_version、title、completed、deadline、plan；后二者必填、可 null，完整原子编辑 |
| PUT /todos/{id}/plan | request_id、base_version、plan（必填，可 null）；设置、改期或清除一个定时计划 |
| PUT /todos/{id}/deadline | request_id、base_version、deadline（必填，可 null）；设置、转换或清除 |
| PUT /todos/{id}/title | request_id、base_version、title |
| PUT /todos/{id}/completion | request_id、base_version、completed: true/false |
| DELETE /todos/{id} | request_id、base_version |

事件 data 为 title、可选 description/location、带类型的 time。定时使用明确偏移/Z，持久化和返回统一为纳秒位固定 9 位的 UTC Z；事件时区用于本地输入/编辑，显示时区用于投影。全天独立保存 [start_date,end_date)，不伪装为 UTC 零点。查询包含单次与重复的全部实际重叠项；最多 1000 活系列、50000 候选/例外检查，以及事件、截止投影和计划投影合计 10000 项（同一待办双角色计两项）；待办清单也最多 10000 项，超限明确报错，无隐式截断。原事件规则、身份和排序见[重复事件协议](docs/16-recurring-events.md)。截止严格形状为 {"type":"date","date":"2026-10-26"} 或 {"type":"instant","at":"2026-10-26T10:00:00.123456789Z","time_zone":"UTC"}；清除后快照省略 deadline，以保留旧历史形状。新筛选排序为显示日期、日期型先于时间点、规范 UTC 时间点、ID BINARY，无截止最后；旧 status-only 查询继续按 ID 排序。计划严格形状为 {"start_at":"2026-10-26T09:00:00.000000000Z","end_at":"2026-10-26T10:00:00.000000000Z","time_zone":"UTC"}；固定纳秒、UTC 结束严格晚于开始、真实重叠查询。plan=today 优先按开始 UTC、结束 UTC、ID BINARY 排序，其他筛选保留原排序。完整边界见[计划合同](docs/18-todo-planning.md)。

categories 为逗号分隔的 events、todo_plans、todo_deadlines 任意非重复组合，none 单独表示全部关闭，省略表示全选。q 最多 256 UTF-8 字节，无 NUL；Rust Unicode 首尾空白忽略，内部空白保留；字面子串、仅 ASCII 大小写不敏感，不做 Unicode 规范化或分词。范围、类别和 q 服务端 AND 组合，匹配在结果限额之前执行；重复实例用最终有效文字和实际改期位置。未选事件不展开重复系列，已选时即使关键词无结果也保留实际工作预算。查询拒绝未知、重复、非法百分号/UTF-8 和超过 2048 原始字节的参数串。省略新参数保留原数组、排序和响应含义；同步始终是完整流。

恢复共用原 series_requests、系列版本及全局历史。不存在例外/用新键重复恢复为持久 409 exception_not_found；旧版本为 version_conflict；父删除为 series_deleted。同键相同恢复只重放首次结果，旧取消/修改键也保持首次收据，不能换成恢复含义。恢复不会建立新系列、事件或独立例外游标。

写入成功返回 200 和对应快照、sequence。新键同状态仍 version+1；同键同规范内容重放首次收据，同键不同内容为 409 idempotency_key_reused。版本竞争只有一个成功；删除留下永久标记，新键不能复活。系列、单次事件、待办、旧记录的 ID/幂等命名空间隔离；系列和单次操作共享系列 version，每次都原子推进。状态、变更、版本、收据、序号同事务提交。

模拟两个终端实际执行并自动清理：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync calendar -- --nocapture
~~~

手动 WSL 调用（凭据通过文件读取；不在参数中写秘密）：

~~~bash
curl --noproxy '*' -fsS --header @credentials/terminal-a.header http://127.0.0.1:3000/devices/me
read -r generation
a() {
  curl --noproxy '*' --fail-with-body --silent --show-error \
    --header @credentials/terminal-a.header \
    --header "X-Personal-Hub-Generation: $generation" \
    --header 'X-Personal-Hub-Sync-Protocol: 6' "$@"
}
a --json '{"request_id":"a-create","id":"example-event","base_version":0,"data":{"title":"示例","time":{"type":"all_day","start_date":"2026-10-24","end_date":"2026-10-25"}}}' http://127.0.0.1:3000/events
a 'http://127.0.0.1:3000/events?start_date=2026-10-01&end_date=2026-11-01&time_zone=Asia%2FHong_Kong'
a 'http://127.0.0.1:3000/sync/changes?after=0&limit=100'
~~~

B 用自己的凭据及首次固定世代独立操作。每页按 sequence 应用全部类型/删除标记，再 POST /sync/ack {"cursor":next_cursor}，用 next_cursor 继续；不能拿 high_watermark 跳页。limit 默认 100、1–200。终端键使用（类型，ID）。这些示例和页面均不构成正式离线客户端。

## 本机备份、校验和恢复

~~~text
personal-hub backup create <existing-db> <new-backup-directory>
personal-hub backup check <backup-directory>
personal-hub backup restore <backup-directory> <new-restore-directory>
~~~

| 格式 1 来源 | create / check | restore |
|---|---|---|
| schema 4 | 精确旧结构、记录/设备/日志/收据/序号严格检查 | 同一已验证私有副本升级至 10；无待办、事件、系列 |
| schema 5 | 再检查待办规则、历史和幂等一致性 | 私有升级至 10；待办保留、事件和系列为空 |
| schema 6 | 再检查全部单次事件时间/历史/幂等 | 私有升级至 10；旧业务保留、系列为空 |
| schema 7 | 再检查系列、规则、单次状态和所有转换/收据 | 私有升级至 10；旧待办无截止，完整保留历史 |
| schema 8 | 再检查截止规范、每次转换、清除/删除和旧详情收据 | 私有升级至 10，旧状态与历史没有计划字段 |
| schema 9 | 再检查计划规范、独立清除、完整转换、当前/历史及新旧收据；禁止新增恢复操作 | 私有升级至 10，旧操作与收据原文保留 |
| schema 10 | 同布局，额外允许并严格核对 restore_instance 前态/成功/冲突 | 完整恢复所有权威，建立新世代 |
| 其他/未知 | 拒绝 | 拒绝 |

SQLite Backup API 包含已提交 WAL 状态；快照时点是首笔成功读取。固定快照之后的写入不在备份内。目录 0700、快照/清单 0600；私有准备、拒绝覆盖的安全发布。check 不迁移或修改原件，restore 使用实际校验的同一份私有内容。

必须显式选择已存在来源和新目标，父目录须存在；不覆盖、不原地热恢复、不自动停止或切换服务。失败/参数错误不打开默认数据库。恢复产生新世代、撤销所有旧设备、清零确认；用新 ID 重新授权并从零拉取/确认覆盖全部类型的基线。同一备份恢复两次产生独立身份。旧凭据、旧世代、合法旧游标、碰巧匹配的版本和缓存均不能绕过。

Windows 示例（由所有者选择实际已存在来源）：

~~~powershell
$sourceDb = '/root/Project/data/personal-hub.sqlite3'
$backupDir = '/root/Project/backups/manual-001'
$restoreDir = '/root/Project/restores/recovery-001'
wsl.exe -d Project --cd /root/Project -- install -d -m 700 backups restores credentials
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub backup create "$sourceDb" "$backupDir"
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub backup check "$backupDir"
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub backup restore "$backupDir" "$restoreDir"
$restoredDb = "$restoreDir/database.sqlite3"
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$restoredDb" /root/Project/scripts/dev-env.sh target/debug/personal-hub device add restored-a credentials/restored-a.header
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$restoredDb" PERSONAL_HUB_BIND=127.0.0.1:3100 /root/Project/scripts/dev-env.sh target/debug/personal-hub
~~~

在 3100 的页面选择新凭据，并点“重建恢复基线”。备份是完整本地敏感制品，摘要只检查损坏，没有加密或签名。详细文件/失败边界保留在[历史阶段 4 报告](docs/12-backup-restore-foundation.md)，当前兼容扩展见[日历完成报告](docs/19-calendar-completion.md)。

## 验收与范围

完整入口：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

2026-10-26 本轮完整入口通过 fmt、严格 Clippy、cargo test --locked、构建、启动/重启/退出和资源校验；**58 单元 + 78 真实进程/HTTP 测试**，0 failed/ignored/filtered。原 53 + 68 场景完整保留。新增类别/关键词组合、限额与工作预算、系列发现与三种恢复、幂等/并发/SQL 整体回滚、新进程精确重放、schema 9 严格旧备份和全类型恢复。

真实浏览器完成同时带计划/截止创建、筛选、月/周/议程、双角色详情、独立改期/清除、完成/取消和删除；还验证 DST 两端选择、原值精度与编辑时区、冲突、真实 500/网络原键重试、刷新重连、正常新进程、恢复两端基线、390 像素/键盘及混合事件。新增类别、关键词、系列与三种恢复也完成真实页面操作、冲突和失败重试。详细事实、性能和限制见[本轮验收报告](docs/19-calendar-completion.md)。阶段 0–9 的历史验证保留在原报告。

独立浏览器演示夹具（3307 端口，仅临时数据，Ctrl+C 自动停止并清理）：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/calendar-browser-fixture.sh
~~~

按输出目录选择 A.header；可从另一进程使用该临时 DB 和 B.header 做竞争测试。完整步骤见[本轮浏览器验收记录](docs/19-calendar-completion.md#真实浏览器)。

测试不读取真实库、不初始化真实所有者；curl 显式 --noproxy '*'，无业务正文或秘密日志。测试服务/临时库/备份/凭据已清理，默认 data 未创建。正常进程、SQL 和 I/O 测试不等于断电/硬件故障证明。

本阶段未改变 Cargo.toml、Cargo.lock 或迁移 1–9，只追加迁移 10（新增恢复操作的文件版本边界，SQL 布局不变）；沿用日历阶段的 chrono/chrono-tz 及现有锁定依赖。无系统包、工具链、全局 Git、代理、SSH、镜像、systemd、网络设置或其他项目变更。可选性能脚本使用 Python 标准库；若 WSL 没有 Python，复用现有 uv 在临时目录准备并清理运行时，不修改系统安装。页面没有运行时 CDN、第三方脚本、Service Worker、离线队列或持久浏览器存储。

可重复性能基线：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/performance-baseline.sh
~~~

固定 release --locked 构建，三档模拟数据，输出计数、P50/P95 和同版本 bundled SQLite 查询计划；不输出业务正文或秘密。HTTP、长基线、备份和四路并发均测量，页面渲染单独测量，未混入 HTTP 数字；结果和局部优化依据见正式报告。此脚本不加入 CI 时间门槛。

私有仓库：[orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)，正常开发/验收/同步见[Git 工作流](docs/10-git-workflow.md)。只上传源码、页面资源、迁移、锁文件、必要脚本和正式文档。

| 文档 | 用途 |
|---|---|
| [AGENTS](AGENTS.md) / [产品范围](docs/01-product-scope.md) / [架构](docs/02-architecture.md) | 协作、需求与当前权威数据边界 |
| [路线图](docs/06-phase-one.md) / [安全边界](docs/07-safety-and-report.md) | 已完成范围及数据保护 |
| [阶段 1](docs/08-server-foundation.md) / [阶段 2](docs/09-persistence-foundation.md) / [阶段 3](docs/11-device-sync-foundation.md) / [阶段 4](docs/12-backup-restore-foundation.md) / [阶段 5](docs/13-time-todo-foundation.md) | 保留当时事实的历史报告；旧协议/schema 描述不作为当前常量 |
| [日历核心](docs/14-calendar-core.md) | 阶段 6 单次事件和页面的历史合同与实测 |
| [重复事件](docs/16-recurring-events.md) | 阶段 7 系列/实例/例外的历史合同和实测 |
| [待办截止](docs/17-todo-deadlines.md) | 阶段 8 历史合同、性能与实测 |
| [待办计划](docs/18-todo-planning.md) | 阶段 9 双角色、组合筛选、协议 6/schema 9、性能与历史实测 |
| [日历完成](docs/19-calendar-completion.md) | 当前完成边界、类别/查找、系列发现/例外恢复、schema 10、兼容与本轮实测 |
| [源码组织](docs/15-source-organization.md) | 源码整理的历史旧新映射及验证；当前新增目录见架构 |
| 本地 docs/03、04、05、environment-report 和原始证据 | 环境专用，仅本地保留 |

当前边界：单所有者/节点/服务，SQLite 串行事务，全部历史与收据保留，范围查询受明确上限约束。本轮日历开发结束，但整个时间管理领域并未全部完成。复杂 RRULE/ICS、“这一次及以后”、拖拽、项目/子任务、重复待办、多执行区间、工时、完整离线终端、自动合并和外部日历不属于本轮。客户端提醒/系统通知独立于服务端日历验收；后续优先财务，只读对照后另定范围。
