# Personal Hub

Rust 模块化单体的个人自托管管理系统。最终包含时间、财务、资料、邮件、密码库五个内置领域，并计划支持完整离线终端及联网同步；需求见[产品范围](docs/01-product-scope.md)。

**日历核心业务与轻量可操作页面已完成（2026-10-24）**：定时/全天事件增删改查、跨午夜/多日/重叠事件、改期、月/周视图、日议程和独立待办区。当前为 **schema 6、同步协议 3、备份格式 1**。格式 1/schema 4、5 旧备份仍可严格检查并恢复升级。模型、完整 API、时间语义及实测见[日历阶段报告](docs/14-calendar-core.md)。

沿用单个 Cargo package、Axum/Tokio、Serde/tracing、rusqlite bundled SQLite/Backup API 和 spawn_blocking。页面是当前服务的本机在线入口，不是完整离线客户端。没有新增其他领域、重复规则、提醒、插件运行时或外部部署平台。正常启动没有示例事件、待办或设备；sync_records 仍是独立测试载体。

## 当前源码结构

2026-10-25 完成职责拆分，业务行为保持日历阶段基线。src 根目录只保留入口和三个目录：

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
    todos/             # 待办模型、规则、查询、写入、HTTP
    events/            # 事件模型、规则、查询、写入、HTTP
    dates.rs           # 日期、时间点、IANA/DST
    text.rs            # 时间领域共用标题规则
    page.rs            # 本机页面与静态资源入口
~~~

单元测试随对应模块归位；web/、migrations/ 和 tests/ 原样保留。core/sync/snapshots.rs 与 core/backup/validation/{todos,events}.rs 是明确的领域适配点，复用时间领域模型和规则。详细文件职责、旧新映射、事务边界及本轮验收见[源码组织报告](docs/15-source-organization.md)。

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
- “新建事件”填写标题、定时或全天、日期/时间及可选描述/地点。点击日历或议程中的事件查看详情并编辑；修改日期/时间即可改期；删除需要再次点确认。
- 定时事件按“事件时区”输入；“显示时区”独立控制日历和议程显示。默认 Asia/Hong_Kong，可输入已知 IANA 名称后应用。夏令时缺口明确报错，歧义时间必须选较早/较晚偏移。
- 全天表单的开始和结束日期均标为“包含”；单日选择相同日期。保存时把最后一天的次日转换为 API 的排他结束日期。全天日期不随显示时区移动。
- 重叠事件逐项展示，不拒绝、不隐藏；跨日事件在所覆盖的各日可见。页面不自动轮询，另一终端修改后可点“刷新数据”；打开详情也会读取最新版本。
- 下方待办区支持新建、改标题、完成/取消完成、删除。待办没有日期，不属于选中日，也不会变成日历事件。
- 版本冲突保留当前表单，可明确“载入最新版本”再编辑。500/网络失败保留冻结的原请求，点击“重试此原请求”或页面重试按钮；重试完成前不能另发写入。关闭页面会清除未确认请求，重新连接后应先核对服务端状态。
- 恢复后的新设备可查看数据，保存前须点“重建恢复基线”；页面处理并确认全部 record/todo/event 类型及删除标记。世代变化或凭据失效会退出并给出重新授权指引，不会替旧请求换世代重发。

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

先用设备凭据 GET /devices/me，取得并固定 sync_generation；响应含 sync_protocol=3、acknowledged_cursor、baseline_required。所有 /events、/calendar/resolve-time、/todos、/sync/* 均需认证和两个唯一请求头：

~~~text
X-Personal-Hub-Generation: <已固定世代>
X-Personal-Hub-Sync-Protocol: 3
~~~

认证/撤销先于世代，世代先于协议、解析、版本、游标和缓存。协议 2 及更早客户端返回 409 sync_protocol_upgrade_required，不能漏掉事件后确认完整流。全部类型共享全局序号、游标和恢复基线。

| 方法、路径 | 请求 |
|---|---|
| POST /events | request_id、id、base_version=0、data |
| GET /events/{id} | 不存在/已删为 404 event_not_found |
| PUT /events/{id} | request_id、base_version、完整 data（可原子切换类型） |
| DELETE /events/{id} | request_id、base_version |
| GET /events | start_date、end_date、time_zone，均必填；半开日期区间，最多 366 天 |
| POST /calendar/resolve-time | local、time_zone；返回一个或两个明确偏移候选，缺口拒绝 |
| POST /todos | request_id、id、base_version=0、title |
| GET /todos 或 /todos/{id} | 列表 status=all/incomplete/completed，默认 all；ID 升序，不分页 |
| PUT /todos/{id}/title | request_id、base_version、title |
| PUT /todos/{id}/completion | request_id、base_version、completed: true/false |
| DELETE /todos/{id} | request_id、base_version |

事件 data 为 title、可选 description/location、带类型的 time。定时使用明确偏移/Z，持久化和返回统一为纳秒位固定 9 位的 UTC Z；事件时区用于本地输入/编辑，显示时区用于投影。全天独立保存 [start_date,end_date)，不伪装为 UTC 零点。查询包含所有重叠事件，完整返回、没有隐式截断。详细形状、长度、排序和错误见[日历协议](docs/14-calendar-core.md)。

写入成功返回 200 和对应快照、sequence。新键同状态仍 version+1；同键同规范内容重放首次收据，同键不同内容为 409 idempotency_key_reused。版本竞争只有一个成功；删除留下永久标记，新键不能复活。事件、待办、旧记录的 ID/幂等命名空间隔离。状态、变更、版本、收据、序号同事务提交。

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
    --header 'X-Personal-Hub-Sync-Protocol: 3' "$@"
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
| schema 4 | 精确旧结构、记录/设备/日志/收据/序号严格检查 | 验证后在同一私有副本升级至 6；无待办、无事件 |
| schema 5 | 再检查待办规则、历史和幂等一致性 | 私有升级至 6；待办保留、事件为空 |
| schema 6 | 再检查全部事件时间类型/日期/时区/历史/幂等 | 完整保留业务，建立新世代 |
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

在 3100 的页面选择新凭据，并点“重建恢复基线”。备份是完整本地敏感制品，摘要只检查损坏，没有加密或签名。详细文件/失败边界保留在[历史阶段 4 报告](docs/12-backup-restore-foundation.md)，当前兼容扩展见[日历阶段报告](docs/14-calendar-core.md)。

## 验收与范围

完整入口：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

2026-10-25 源码整理后完整入口通过 fmt、严格 Clippy、cargo test --locked、实际构建和阶段 1–6 进程回归；**33 单元 + 37 真实进程/HTTP 测试**全部保留并运行通过，0 failed/ignored。新增核对 /、/calendar、CSS/JavaScript 的状态、Content-Type 和嵌入内容校验和。本轮真实浏览器针对性冒烟通过临时凭据连接、月/周/日议程、事件创建/编辑改期、待办创建/完成/改标题和刷新；日历阶段的完整时区/DST、错误重试、窄窗口和恢复页面证据保留在[阶段 6 报告](docs/14-calendar-core.md)，不将历史结果冒充本轮重测。

独立浏览器演示夹具（3307 端口，仅临时数据，Ctrl+C 自动停止并清理）：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/calendar-browser-fixture.sh
~~~

按输出目录选择 A.header；可从另一进程使用该临时 DB 和 B.header 做竞争测试。完整步骤见[浏览器验收记录](docs/14-calendar-core.md#浏览器实测)。

测试不读取真实库、不初始化真实所有者；curl 显式 --noproxy '*'，无业务正文或秘密日志。测试服务/临时库/备份/凭据已清理，默认 data 未创建。正常进程、SQL 和 I/O 测试不等于断电/硬件故障证明。

本轮结构整理未改变 Cargo.toml、Cargo.lock 或迁移 1–6；沿用日历阶段的 chrono/chrono-tz 及现有锁定依赖。无系统包、工具链、全局 Git、代理、SSH、镜像、systemd、网络设置或其他项目变更。页面没有运行时 CDN、第三方脚本、Service Worker、离线队列或持久浏览器存储。

私有仓库：[orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)，正常开发/验收/同步见[Git 工作流](docs/10-git-workflow.md)。只上传源码、页面资源、迁移、锁文件、必要脚本和正式文档。

| 文档 | 用途 |
|---|---|
| [AGENTS](AGENTS.md) / [产品范围](docs/01-product-scope.md) / [架构](docs/02-architecture.md) | 协作、需求与当前权威数据边界 |
| [路线图](docs/06-phase-one.md) / [安全边界](docs/07-safety-and-report.md) | 已完成范围及数据保护 |
| [阶段 1](docs/08-server-foundation.md) / [阶段 2](docs/09-persistence-foundation.md) / [阶段 3](docs/11-device-sync-foundation.md) / [阶段 4](docs/12-backup-restore-foundation.md) / [阶段 5](docs/13-time-todo-foundation.md) | 保留当时事实的历史报告；旧协议/schema 描述不作为当前常量 |
| [日历核心](docs/14-calendar-core.md) | 当前 API、时间语义、协议 3、schema 6、旧备份及实测 |
| [源码组织](docs/15-source-organization.md) | 当前目录、职责、依赖方向、旧新映射及结构整理验证 |
| 本地 docs/03、04、05、environment-report 和原始证据 | 环境专用，仅本地保留 |

当前边界：单所有者/节点/服务，SQLite 串行事务，全部历史与收据保留；不分页、不压缩。完整离线终端、其他领域、重复/提醒、自动合并、外部日历服务和通用平台留待后续。
