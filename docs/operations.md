# 运行、页面与备份

本文件维护当前操作与 API 入口。产品取舍见[产品范围](01-product-scope.md)，数据权威和持久合同见[架构](02-architecture.md)，开发与隔离验证见[开发指南](development.md)。历史报告中的命令与版本代表当时状态。

正式模块名称为**日程、记账**；日历是日程的视图。以下操作只覆盖当前已实现能力，项目与子任务仍属日程既定待完成范围，尚无页面或 API；日程整体未完成。完整边界见[产品范围](01-product-scope.md)。`time`、`finance` 目录和既有 URL 保持。

## 本地 AI / MCP 接入

同一二进制支持 `personal-hub mcp --config /absolute/private/config.json`，由本机 AI 软件经 stdio 启动，再连接所有者明确指定的已运行 HTTP 实例。该模式不启动或初始化账本。专用设备、Windows wsl.exe/Codex 模板、49 个工具、只读开关、明确确认、完整基线和未知结果重试统一见 [MCP 使用](mcp.md)。不会修改全局客户端配置；用户的生产连接仍须所有者选择地址并发放专用设备。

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

## 日程页面实际操作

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
- 恢复后的新设备可查看数据，保存前须点“重建恢复基线”；页面处理并确认全部 record/todo/event/series/finance 类型及删除标记。世代变化或凭据失效会退出并给出重新授权指引，不会替旧请求换世代重发。

## 记账入口

打开同一服务的 /finance（例如 http://127.0.0.1:3000/finance），使用已授权设备凭据。账户、周期计划与手动入账、全部账单、月汇总/预算及精确金额、未来日期、分页刷新、专用余额调整和 API 的唯一合同见[记账使用与接口](finance.md)。日历与记账页面都处理包含记账的完整恢复基线；凭据不跨页面落地保存。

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

此时浏览器访问 http://127.0.0.1:3100/calendar。另一新进程可验证这个实例的健康：

~~~powershell
wsl.exe -d Project -- curl --noproxy '*' -fsS -i http://127.0.0.1:3100/health
~~~

GET /health 保持 200、application/json、精确 15 字节 {"status":"ok"}，仅表示进程存活。

## 正式业务与同步

先用设备凭据 GET /devices/me，取得并固定 sync_generation；响应含 sync_protocol=8、acknowledged_cursor、baseline_required。所有 /finance/*、/events、/event-series、/calendar/resolve-time、/todos、/sync/* 均需认证和两个唯一请求头：

~~~text
X-Personal-Hub-Generation: <已固定世代>
X-Personal-Hub-Sync-Protocol: 8
~~~

认证/撤销先于世代，世代先于协议、解析、版本、游标和缓存。协议 7 及更早客户端返回 409 sync_protocol_upgrade_required，不能忽略记账权威后确认完整流。全部类型共享全局序号、游标和恢复基线。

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

事件 data 为 title、可选 description/location、带类型的 time。定时使用明确偏移/Z，持久化和返回统一为纳秒位固定 9 位的 UTC Z；事件时区用于本地输入/编辑，显示时区用于投影。全天独立保存 [start_date,end_date)，不伪装为 UTC 零点。查询包含单次与重复的全部实际重叠项；最多 1000 活系列、50000 候选/例外检查，以及事件、截止投影和计划投影合计 10000 项（同一待办双角色计两项）；待办清单也最多 10000 项，超限明确报错，无隐式截断。原事件规则、身份和排序见[重复事件协议](16-recurring-events.md)。截止严格形状为 {"type":"date","date":"2026-10-26"} 或 {"type":"instant","at":"2026-10-26T10:00:00.123456789Z","time_zone":"UTC"}；清除后快照省略 deadline，以保留旧历史形状。新筛选排序为显示日期、日期型先于时间点、规范 UTC 时间点、ID BINARY，无截止最后；旧 status-only 查询继续按 ID 排序。计划严格形状为 {"start_at":"2026-10-26T09:00:00.000000000Z","end_at":"2026-10-26T10:00:00.000000000Z","time_zone":"UTC"}；固定纳秒、UTC 结束严格晚于开始、真实重叠查询。plan=today 优先按开始 UTC、结束 UTC、ID BINARY 排序，其他筛选保留原排序。完整边界见[计划合同](18-todo-planning.md)。

categories 为逗号分隔的 events、todo_plans、todo_deadlines 任意非重复组合，none 单独表示全部关闭，省略表示全选。q 最多 256 UTF-8 字节，无 NUL；Rust Unicode 首尾空白忽略，内部空白保留；字面子串、仅 ASCII 大小写不敏感，不做 Unicode 规范化或分词。范围、类别和 q 服务端 AND 组合，匹配在结果限额之前执行；重复实例用最终有效文字和实际改期位置。未选事件不展开重复系列，已选时即使关键词无结果也保留实际工作预算。查询拒绝未知、重复、非法百分号/UTF-8 和超过 2048 原始字节的参数串。省略新参数保留原数组、排序和响应含义；同步始终是完整流。

恢复共用原 series_requests、系列版本及全局历史。不存在例外/用新键重复恢复为持久 409 exception_not_found；旧版本为 version_conflict；父删除为 series_deleted。同键相同恢复只重放首次结果，旧取消/修改键也保持首次收据，不能换成恢复含义。恢复不会建立新系列、事件或独立例外游标。

写入成功返回 200 和对应快照、sequence。新键同状态仍 version+1；同键同规范内容重放首次收据，同键不同内容为 409 idempotency_key_reused。版本竞争只有一个成功；删除留下永久标记，新键不能复活。系列、单次事件、待办、旧记录的 ID/幂等命名空间隔离；系列和单次操作共享系列 version，每次都原子推进。状态、变更、版本、收据、序号同事务提交。

手动 WSL 调用（凭据通过文件读取；不在参数中写秘密）：

~~~bash
curl --noproxy '*' -fsS --header @credentials/terminal-a.header http://127.0.0.1:3000/devices/me
read -r generation
a() {
  curl --noproxy '*' --fail-with-body --silent --show-error \
    --header @credentials/terminal-a.header \
    --header "X-Personal-Hub-Generation: $generation" \
    --header 'X-Personal-Hub-Sync-Protocol: 8' "$@"
}
a --json '{"request_id":"a-create","id":"example-event","base_version":0,"data":{"title":"示例","time":{"type":"all_day","start_date":"2026-10-24","end_date":"2026-10-25"}}}' http://127.0.0.1:3000/events
a 'http://127.0.0.1:3000/events?start_date=2026-10-01&end_date=2026-11-01&time_zone=Asia%2FHong_Kong'
a 'http://127.0.0.1:3000/sync/changes?after=0&limit=100'
~~~

B 用自己的凭据及首次固定世代独立操作。每页按 sequence 应用全部类型/删除标记，再 POST /sync/ack {"cursor":next_cursor}，用 next_cursor 继续；不能拿 high_watermark 跳页。limit 默认 100、1–200。终端键使用（类型，ID）。这些示例和页面均不构成正式离线客户端。

页面路径与凭据选择方式保持。页面和样式源码现在按 `web/time/`、`web/finance/` 组织，服务仍内置并从原页面及脚本/CSS URL 提供原生模块；使用支持原生 ES modules 和 BigInt 的浏览器。维护导航见[架构](02-architecture.md)与[开发指南](development.md)，不需要额外前端服务或构建步骤。

## 本机备份、校验和恢复

~~~text
personal-hub backup create <existing-db> <new-backup-directory>
personal-hub backup check <backup-directory>
personal-hub backup restore <backup-directory> <new-restore-directory>
~~~

| 格式 1 来源 | create / check | restore |
|---|---|---|
| schema 4 | 精确旧结构、记录/设备/日志/收据/序号严格检查 | 同一已验证私有副本升级至 12；无待办、事件、系列 |
| schema 5 | 再检查待办规则、历史和幂等一致性 | 私有升级至 12；待办保留、事件和系列为空 |
| schema 6 | 再检查全部单次事件时间/历史/幂等 | 私有升级至 12；旧业务保留、系列为空 |
| schema 7 | 再检查系列、规则、单次状态和所有转换/收据 | 私有升级至 12；旧待办无截止，完整保留历史 |
| schema 8 | 再检查截止规范、每次转换、清除/删除和旧详情收据 | 私有升级至 12，旧状态与历史没有计划字段 |
| schema 9 | 再检查计划规范、独立清除、完整转换、当前/历史及新旧收据；禁止新增恢复操作 | 私有升级至 12，旧操作与收据原文保留 |
| schema 10 | 同布局，允许并严格核对 restore_instance 前态/成功/冲突 | 私有升级至 12；日程权威/历史完整保留，记账为空 |
| schema 11 | 新增记账整数金额、永久端点、全局时序重放、日末余额、投影、成功/冲突/零差额收据严格校验 | 私有升级至 12；记账保留，周期账单为空 |
| schema 12 | 再核对月规则、稳定账期、跳过/确认事实、首次与当前交易关联，以及全部多快照和无变更收据 | 恢复日程与五种记账权威，建立新世代 |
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

在 3100 的页面选择新凭据，并点“重建恢复基线”。备份是完整本地敏感制品，摘要只检查损坏，没有加密或签名。详细文件/失败边界保留在[历史阶段 4 报告](12-backup-restore-foundation.md)，日历基础阶段的兼容证据见[历史验收报告](19-calendar-completion.md)。
