# 运行、页面与备份

当前合同为 schema 34，协议 16、备份格式 1。支持从版本 30 起顺序升级。

本文件维护当前操作与 API 入口。产品取舍见[产品范围](01-product-scope.md)，数据权威和持久合同见[架构](02-architecture.md)，开发与隔离验证见[开发指南](development.md)。历史报告中的命令与版本代表当时状态。

正式模块名称为**日程、记账、资料、邮件**。日历是日程的视图。日程已验收日历、待办及项目／子任务等能力，模块整体仍在开发。源码继续使用 `time`、`finance` 等技术标识。[产品范围](01-product-scope.md)

网页共享登录。工作台可以查看和撤销登录会话。离线可以查看缓存，提交需要联网。

## 失败排查

在服务标准错误或 systemd 日志中按时间和 `component` 查找。HTTP 5xx 记录路由模板及状态码，结合同时段 `database` 的操作名或 SQLite 错误类别排查。探针故障看 `probe`。备份命令失败看 `backup` 的 create、check 或 restore 和相邻的命令诊断。收信失败看 `mail` 的提供方与错误码，授权问题看 `oauth` 的 callback、refresh。MCP 适配器在自己的 stderr 记录发送失败、服务端 5xx 和失败的工具名，stdout 仅传协议。

错误定位使用固定操作名、路由模板、受控错误码和数值状态。不要把请求 URL、授权头、OAuth 参数、邮件或资料正文、工具参数、SQL 或远端错误原文加入日志。

## 本地 AI / MCP 接入

本机 AI 经 stdio 启动 Personal Hub 适配器。Windows 直接运行 personal-hub.exe，Linux 使用 personal-hub。适配器和浏览器访问同一 HTTPS 域名，开发实例也可使用回环 HTTP。先用访问密钥执行一次 `mcp login`，程序保存程序会话。当前共有 76 个工具，只读配置发现 33 个。[MCP 合同](mcp.md)

## Windows 本机试用

以下示例使用 `/root/Project/data/key-preview/personal-hub.sqlite3`，只监听 `127.0.0.1:3001`；不表示该实例当前正在运行。已有此路径时先核对其归属和所有者状态，不覆盖数据。启动后先用下方邀请授权，再从[首页](http://127.0.0.1:3001/)进入四模块，也可直接打开 `/calendar`、`/finance`、`/materials` 或 `/mail`。

首次使用时，在实例主机的交互式 PowerShell 终端执行以下命令。`owner init` 只用于尚未初始化所有者的库；已按新协议初始化时使用原访问密钥，不重复初始化。若目标服务已运行，不再启动第二个进程。启动前核对端口空闲。

~~~powershell
$previewDb = '/root/Project/data/key-preview/personal-hub.sqlite3'
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh install -d -m 700 /root/Project/data/key-preview
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh scripts/build-frontend.sh
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env "PERSONAL_HUB_DB_PATH=$previewDb" /root/Project/target/debug/personal-hub owner init
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env -u PERSONAL_HUB_PUBLIC_ORIGIN "PERSONAL_HUB_DB_PATH=$previewDb" PERSONAL_HUB_BIND=127.0.0.1:3001 /root/Project/target/debug/personal-hub entry invite
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env -u PERSONAL_HUB_PUBLIC_ORIGIN "PERSONAL_HUB_DB_PATH=$previewDb" PERSONAL_HUB_BIND=127.0.0.1:3001 /root/Project/target/debug/personal-hub
~~~

`owner init` 生成带 `phubk2_` 前缀的 256 位随机访问密钥，仅在命令提交成功后向本机终端显示一次。直接复制整串到页面的「访问密钥」输入框，并由所有者保管。避免录制终端或将密钥重定向到日志。服务端只保存验证值。网页刷新和模块切换共用 Cookie 会话。

## 本机密钥与会话管理

管理命令均要求显式 `PERSONAL_HUB_DB_PATH`。将上例可执行文件后的参数替换为所需命令。

| 命令 | 作用 |
|---|---|
| `owner status` | 查看是否已初始化密钥 |
| `owner init` | 为尚无所有者的库生成密钥 |
| `owner rotate` | 更换登录密钥并撤销全部会话 |
| `owner revoke-all` | 撤销全部会话，继续使用同一密钥登录 |

首次访问和备份恢复见[私人入口管理](deployment.md#https-入口)。所有者各会话对四个模块同权，客户端按模块选取数据。在线退出立即撤销当前会话。离线退出先阻断本机访问，恢复联网后补发注销。下一次成功登录清理所有失效会话，不清除邀请、有效入口或业务回执。网页绝对／闲置期限为 30／7 天，程序为 90／30 天。

## 日程页面实际操作

- 用“月 / 周”切换视图；“今天”、上一/下一周期或日期选择器导航。点击日期查看该日日议程。窄窗口可横向滚动日历，议程排列在下方。
- “新建事件”选择不重复，或每日/周/月/年及每 N 周期；每周可选多个星期，首次日期会自动对齐，结束可选不结束、次数或包含当天的本地日期。活动安排和关键节点均可重复。
- 重复实例带 ↻ 标识。详情先选择“仅这一次”或“整个系列”，按钮会明确范围；取消/删除需再次确认。单次改期保持原身份，取消不补次数；整组删除覆盖全部实例和改期例外。
- 起始计入次数，月末/闰日取目标月最后一天；未来 DST 缺口跳过并计次、折叠取较早时间点，定时保持精确经过时长。存在单次例外后，整组只可改标题/描述/地点，规则和时间锁定，所有例外完整保留。
- 单次事件支持完整编辑、改期和切换活动安排／关键节点；不提供单次事件与系列互转或“这一次及以后”。“管理重复系列”可查找任何活系列，并查看、确认恢复单次修改、改期和取消；全部例外移除后才解除整组时间/规则锁。
- 日历上方勾选事件、待办计划、待办截止后点“应用筛选”，可单选、多选或全部关闭；关键词查当前完整范围的事件标题/描述/地点和待办标题，匹配最终有效内容与实际位置。“清除查找”保留所选类别。当前筛选与空结果有明确显示，独立于下方待办清单 status/due/plan。
- 系列管理每页 25 项，列表查找默认文字和 ID，与日历范围/类别/关键词独立；全部取消或移到窗口外仍可发现。详情按原 position 和系列本地日期标识例外；恢复须再次确认，撤销该位置的完整例外。其他例外保留，永久删除的父系列不能恢复；DST 缺口恢复后可能合法地没有实例。
- 在工作台首页点击日期旁的时区，可选 IANA 时区或使用设备当前时区，默认 Asia/Hong_Kong。应用后所有模块共享，记账按此确定业务日。定时事件、任务、截止和完成时间统一输入。夏令时缺口报错，歧义时间必须选较早或较晚偏移。已有重复系列使用其原时区维持规则。
- 活动勾选「全天」后按日期保存，单日只填一次，点「跨日」可另选最后一天。表单包含最后一天，接口使用次日作为排他结束日期。全天日期不随时区移动。
- 重叠事件逐项展示，不拒绝、不隐藏；跨日事件在所覆盖的各日可见。页面空闲且可见时每分钟刷新，另一终端修改后也可点“刷新数据”；打开详情会读取最新版本。
- 新建任务默认全天，可添加时间、移除日期、单独添加截止和选择分组。一次提交保存标题、最多 32 个时段及可选截止。日历和清单都打开同一待办 ID、版本；编辑时标题、时段、截止、完成状态和独立完成时间一次保存，删除须确认。日期型包含截止当天；时间点到点即逾期，IANA 输入复用明确的 DST 缺口/折叠处理。多时段与旧完成时间边界见[执行时段合同](time.md#执行时段与完成时间)。
- 待办清单由服务端按完成状态、截止分类与计划安排使用 AND 组合筛选。今日包含今天已到点的未完成项，故与“逾期”有交集；逾期只含未完成项，未来指今天之后。分类依据的服务器 as_of、今天和显示时区在页面可见；每分钟、回到页面或手动刷新更新，编辑期间保留当前依据。今日计划按真实重叠判断，包括今天较早结束及跨午夜进入今天的区间；未安排只表示计划为空，过去的计划仍保留。没有隐藏改时接口。
- 月/周/议程按所选类别和关键词展示事件、待办计划和截止标记，不受清单筛选影响；日期型保持公历日期，时间点按显示时区归日。完成保留计划与截止；清除计划只移除计划投影，清除截止只移除截止投影，删除则所有入口消失。计划是准备执行的时段，截止是最晚完成信息，二者均不代表实际工时或完成时间。
- 版本冲突保留当前表单，可明确“载入最新版本”再编辑。500、网络失败或无法核对的回执会保留原请求。重新登录、刷新或回到页面后，可用“重试原请求”沿用原键和正文。未确认时页面暂停新写入。

## 资料入口

`/materials` 提供笔记、文件、书签、分类标签、组合搜索与关联。上传下载需要联网。见[资料](material.md)。

## 记账入口

`/finance` 提供账户、流水、调整、预算和每月周期账单。每笔动账必须由用户或受明确指令的 AI 操作。见[记账](finance.md)。

## 配置与健康

邮件的 `/mail` 网页、正式 API 与适配器已实现，已通过必要隔离验收，尚未连接真实邮箱。配置为可选项；未设置邮件密钥不妨碍其他模块启动，`GET /mail/config` 返回 `graph`、`gmail`、`inbound_domains`、`credentials_ready`，未就绪时拒绝新授权和需要凭据的远端调用。

| 配置/行为 | 当前语义 |
|---|---|
| PERSONAL_HUB_BIND 未设置 | 127.0.0.1:3000 |
| PERSONAL_HUB_BIND 显式监听 | 仅回环数字 IP:端口；IPv6 用 [::1]:3000；端口 0 由 OS 分配 |
| PERSONAL_HUB_DB_PATH 未设置 | 启动目录下 data/personal-hub.sqlite3 |
| 自定义数据库 | 管理命令和服务必须传入同一路径 |
| PERSONAL_HUB_PUBLIC_ORIGIN | 未设置仅回环 HTTP 开发；设置时须精确 HTTPS origin，无路径/凭据/查询，启用 Secure Cookie |
| PERSONAL_HUB_AGENT_ORIGIN | 独立 HTTPS 源或 [WireGuard 内网 HTTP 源](deployment.md#wireguard-内网-agent)。后者同时指定 Agent 监听地址。缺失或无效时不生成一键安装命令 |
| 相对/含空格路径 | 按启动目录解析，保留完整路径 |
| 正常启动 | 读取配置，初始化新库或校验当前结构，再启动 HTTP 服务。重复启动保持世代，版本 30 之前和高于当前版本的库会被拒绝 |
| 失败/退出 | 主站配置无效、主库打开失败或主站监听失败退出 1。Agent 监听失败不阻塞主站。Ctrl+C 正常退出 0 |
| 配置来源 | 进程环境；不加载 .env，不更改父进程或系统设置 |
| 日志 | 生命周期、路径、版本；不记录业务正文、凭据、认证头或摘要 |

邮件配置由同一服务的进程环境读取，不读取 `.env`，不自动生成生产凭据密钥：

| 变量 | 用途 |
|---|---|
| `PERSONAL_HUB_MAIL_INBOUND_DOMAINS` | 自建邮箱允许的域名，逗号分隔，最多 20 个 |
| `PERSONAL_HUB_MAIL_INBOUND_TOKEN` | 独立投递令牌，32 字节随机数的小写十六进制。与域名同时配置或同时留空 |
| `PERSONAL_HUB_MAIL_KEY_FILE` | 独立 AES-256-GCM 密钥文件的绝对路径；32 个原始字节、普通文件、服务用户所有、0600，拒绝符号链接和组／其他用户权限。单独安全备份，不能提交 Git |
| `PERSONAL_HUB_MAIL_GRAPH_CLIENT_ID`、`PERSONAL_HUB_MAIL_GRAPH_CLIENT_SECRET` | 已注册 Microsoft 应用的服务端配置；不要放入前端或命令日志 |
| `PERSONAL_HUB_MAIL_GRAPH_TENANT` | 默认为 `common` |
| `PERSONAL_HUB_MAIL_GRAPH_REDIRECT_URI` | 注册的 HTTPS 回调，路径必须为 `/mail/oauth/callback`，无查询或片段 |
| `PERSONAL_HUB_MAIL_ALLOW_LOOPBACK_HTTP=1` | 仅开发显式允许带端口的数字回环 HTTP。Graph 的 `PERSONAL_HUB_MAIL_GRAPH_BASE`、`PERSONAL_HUB_MAIL_GRAPH_AUTH_ORIGIN` 覆盖也只能在此模式指向回环；生产固定官方来源 |

Gmail 与 Outlook 先配置邮件密钥和只读 OAuth，然后手动同步。自建邮箱配置独立域名列表与投递凭据，在网页创建地址即启用收件。网页可整理本地标签、归档和关联，阅读纯文本或沙箱 HTML，下载已接收附件。详见[邮件合同](mail.md)。

自定义实例：

~~~powershell
$dbPath = '/root/Project/data/selected.sqlite3'
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env -u PERSONAL_HUB_PUBLIC_ORIGIN "PERSONAL_HUB_DB_PATH=$dbPath" PERSONAL_HUB_BIND=127.0.0.1:3100 target/debug/personal-hub entry invite
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env -u PERSONAL_HUB_PUBLIC_ORIGIN "PERSONAL_HUB_DB_PATH=$dbPath" PERSONAL_HUB_BIND=127.0.0.1:3100 target/debug/personal-hub
~~~

用该命令签发的一次性邀请链接进入，使用此库的访问密钥登录后再打开 http://127.0.0.1:3100/calendar。另一新进程可验证这个实例的健康：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh curl --noproxy 127.0.0.1 -fsS -i http://127.0.0.1:3100/health
~~~

GET /health 保持 200、application/json、精确 15 字节 {"status":"ok"}，仅表示进程存活。

Linux 服务器的部署模板使用 PERSONAL_HUB_BIND=127.0.0.1:3000，并设置 PERSONAL_HUB_PUBLIC_ORIGIN=https://hub.example.invalid（用实际域名替换）。DNS 指向服务器 IP，TLS 反向代理使用该域名的可信证书并保留原 Host 和 Origin。代理限制请求大小并对会话接口禁用缓存，主站后端仅在服务器回环监听。网页登录与 MCP 登录的 Host 和 Origin 必须与配置的 HTTPS 入口匹配。生产域名和代理由部署时配置。

Gmail 使用 `PERSONAL_HUB_MAIL_GMAIL_CLIENT_ID`、`_CLIENT_SECRET`、`_REDIRECT_URI`，服务器完成 Google Web OAuth；Outlook/Gmail 的 scope、Testing 限制和最少配置步骤见[OAuth 配置](mail.md#gmail-与-outlook-oauth-只读授权)。断开仅删除 Hub 连接凭据和授权状态，不撤销提供方账户里整个应用的授权。

自建邮箱配置、灰度切换、补投和恢复边界见[自建邮箱运行](selfhost-mail.md)。

## 正式业务与同步

登录后使用 `GET /auth/context` 获取世代和协议。普通请求带以下请求头。

~~~text
X-Personal-Hub-Generation: <已固定世代>
X-Personal-Hub-Sync-Protocol: 16
~~~

先验证会话、世代和协议。业务接口无首次全量拉取要求。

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
| POST /todos | request_id、id、base_version=0、title；可选 deadline、plan、extra_plans、relations、completed、completed_at |
| GET /todos | 保留 status=all/incomplete/completed、due=all/today/overdue/future/none；plan=all/today/none，可选 project_id/parent_id；使用 due 或 plan 须显式 time_zone，返回同一 reference |
| GET /todos/{id} | 当前完整待办权威；未知或已删除为 404 todo_not_found |
| PATCH /todos/{id} | request_id、base_version 和至少一个待修改字段。一次提交共享一个版本，省略字段保留，清除规则见[待办写入](time.md#执行时段数据与-api) |
| DELETE /todos/{id} | request_id、base_version；有子任务时阻止 |
| GET/POST /projects、GET/PUT/DELETE /projects/{id} | 项目／时期的日期、父级与详情管理，见[日程关系合同](time.md#项目时期与子任务) |

事件 data 为 title、可选 description/location、带类型的 time。定时使用明确偏移/Z，持久化和返回统一为纳秒位固定 9 位的 UTC Z；事件时区用于本地输入/编辑，显示时区用于投影。关键节点使用 `date`（`date` 字段）或 `instant`（`at`、`time_zone` 字段）。全天事件独立保存 [start_date,end_date)，不伪装为 UTC 零点。查询包含单次与重复的全部实际重叠项；最多 1000 活系列、50000 候选/例外检查，以及事件、截止投影和计划投影合计 10000 项（同一待办双角色计两项）；待办清单也最多 10000 项，超限明确报错，无隐式截断。早期重复事件交付报告归档在 Git 标签 `archive/milestone-reports-2026-11`。截止严格形状为 {"type":"date","date":"2026-10-26"} 或 {"type":"instant","at":"2026-10-26T10:00:00.123456789Z","time_zone":"UTC"}；清除后快照省略 deadline，以保留旧历史形状。新筛选排序为显示日期、日期型先于时间点、规范 UTC 时间点、ID BINARY，无截止最后；旧 status-only 查询继续按 ID 排序。计划严格形状为 {"start_at":"2026-10-26T09:00:00.000000000Z","end_at":"2026-10-26T10:00:00.000000000Z","time_zone":"UTC"}；固定纳秒、UTC 结束严格晚于开始、真实重叠查询。plan=today 优先按开始 UTC、结束 UTC、ID BINARY 排序，其他筛选保留原排序。多时段与计划边界见[日程合同](time.md#执行时段与完成时间)，早期计划交付报告归档在 Git 标签 `archive/milestone-reports-2026-11`。

categories 为逗号分隔的 events、todo_plans、todo_deadlines 任意非重复组合，none 单独表示全部关闭，省略表示全选。q 最多 256 UTF-8 字节，无 NUL；Rust Unicode 首尾空白忽略，内部空白保留；字面子串、仅 ASCII 大小写不敏感，不做 Unicode 规范化或分词。范围、类别和 q 服务端 AND 组合，匹配在结果限额之前执行；重复实例用最终有效文字和实际改期位置。未选事件不展开重复系列，已选时即使关键词无结果也保留实际工作预算。查询拒绝未知、重复、非法百分号/UTF-8 和超过 2048 原始字节的参数串。省略新参数保留原数组、排序和响应含义；同步始终是完整流。

恢复共用原 series_requests、系列版本及全局历史。不存在例外/用新键重复恢复为持久 409 exception_not_found；旧版本为 version_conflict；父删除为 series_deleted。同键相同恢复只重放首次结果，旧取消/修改键也保持首次收据，不能换成恢复含义。恢复不会建立新系列、事件或独立例外游标。

写入成功返回 200 和对应快照、sequence。新键同状态仍 version+1；同键同规范内容重放首次收据，同键不同内容为 409 idempotency_key_reused。版本竞争只有一个成功；删除留下永久标记，新键不能复活。系列、单次事件、待办的 ID/幂等命名空间隔离；系列和单次操作共享系列 version，每次都原子推进。状态、变更、版本、收据、序号同事务提交。

网页通过私人入口登录，浏览器自动携带 Cookie。写操作使用会话 CSRF。程序向 `POST /auth/login` 提交 `auth_key` 与 `program:true`，后续携带 Bearer 令牌。参见[认证和读写](26-owner-access-sync-design.md)。

`GET /sync/changes` 的 `limit` 默认 100、范围 1–200，只限制最多条数，不保证固定页长。每页以包含响应外壳和 JSON 转义的 1 MiB 为字节预算；首个历史项单独超过预算时仍完整返回，保证游标可前进。短页仍可能 `has_more:true`，须按返回的 `next_cursor` 继续，直到 `has_more:false`。

按模块访问 GET /sync/modules/{scope}/changes?current=true&after=0&limit=200，每个对象只取最后一次变化。当前版本模式以本模块的最后变化序号为上限。省略 current 则按全局序号返回本模块各版本，两种读取方式分别维护本地游标。按 next_cursor 继续，落盘时将数据与游标放在同一事务内。遇到 409 后先核对再用新键提交。

正常二进制内置网页资源。浏览器需要 ES modules、BigInt、IndexedDB 和 Web Locks。详见[网页会话和缓存](web.md)。
项目／时期与子任务从日程页“项目／时期”和任务详情进入。日期不推移任务；完成各自独立，删除前须明确移动或解除引用，不级联丢失任务。完整日期、层次、归属／关联、API 与限制只在[日程关系合同](time.md#项目时期与子任务)维护。

## 本机诊断与存储

受管安装在安装目录下使用以下命令。后三个命令也可直接用 Rust 二进制并指定 `PERSONAL_HUB_DB_PATH`。所有详细结果仅在本机输出。公网 `GET /health` 保持轻量存活检查。

~~~sh
bin/personal-hubctl diagnose
bin/personal-hubctl inspect
bin/personal-hubctl storage
bin/personal-hubctl collect-uploads
~~~

- `diagnose` 不打开 SQLite。查看受管进程、必要配置、文件是否存在、升级门禁、数据分区可用字节和备份目录。`latest_snapshot_mtime` 是找到非空主库快照和清单时最新清单的 Unix 修改时间，0 表示未找到。它无法证明可恢复性。
- `inspect` 只读打开已有主库，核对应用标识、完整结构、版本和世代格式，检查邮件配置、密钥文件类型、归属、长度及权限，并只读核对独立探针库。主库缺失、结构不符、已配置 OAuth 邮箱缺少密钥或已有探针库异常均返回失败。未初始化探针单独标注。仅使用自建收件时无需 mail.key。此命令不连接邮件服务，不重放历史，不初始化或修复数据库。
- `storage` 在一次主库读事务中输出 JSON。文件长度 `main_bytes`、`wal_bytes`、`probe_bytes` 为采样值，缺少 WAL 或探针文件记 0。页大小乘总页数和空闲页数分别为 `allocated_bytes` 和 `reusable_bytes`。这些值有重叠，不能相加估算实际磁盘占用。
- `modules` 按模块统计当前有效对象、删除标记、变化和普通请求回执。日程包含五类权威对象，邮件含账户、文件夹和邮件。邮件效果回执另计 `mail_effect_receipts`。`material_bytes` 和 `mail_bytes` 分别按各自 BLOB 表中去重后的长度求和。`unused_uploads` 给出无引用数量及字节，其中 `eligible_count`、`eligible_bytes` 为已满 24 小时的子集。以上是逻辑内容量，不读取文件正文。
- `collect-uploads` 是写操作，按[资料规则](material.md)回收无引用上传，报告删除数量。有实际删除或空闲页达 4 MiB 时执行 VACUUM，随后尝试截断 WAL。请在低峰安排，压缩期间会占用写锁，建议预留至少两倍库大小的临时空间。若压缩失败，删除已提交，可在停服后对主库执行 VACUUM 和 PRAGMA wal_checkpoint(TRUNCATE)。按需执行或使用[可选定时备份](deployment.md#可选定时备份)附带的成功后回收。

### 历史裁剪

邮件移入回收站后保留 30 天。服务启动时和每小时在服务内清理到期邮件，无需另设定时任务。永久删除和删除自建邮箱会立即清理对应历史内容和无引用邮件 BLOB，不依赖手动裁剪。SQLite 可重用释放的页，主库文件通常不会立即缩小。删除邮件不会触发 VACUUM。使用 `storage` 查看 `mail_bytes` 和 `reusable_bytes`。已有备份仍保留创建时的数据，恢复旧备份可能重新带回已删邮件和地址。升级前保存一致备份和独立的原 mail.key，并同步更新 MCP 客户端、刷新网页，以识别回收站状态。

除上述永久清理外默认保留全部历史。先创建可恢复备份并核对未确认请求，再按需运行 `personal-hubctl prune-history 10000`。参数表示至少保留最近多少条全局变化，0 表示裁到当前高水位。遇到多对象记账或邮件操作时，边界向前退到完整事务之前。命令持有写锁执行校验和裁剪，释放的页可供后续写入复用。

边界内每个对象保留最后快照或墓碑，保留记账账户历史。自建投递依据持久的来源身份去重。裁剪旧回执正文后保留命名空间、对象类型和请求键，同键返回 409 `receipt_expired`，须核对实际状态。日历冲突按其引用的对象版本判断。邮件移除旧效果回执和已无保留版本引用的内容。备份验证基线摘要、当前投影、边界后无缺口的流水与回执。变化页按实际序号推进，旧客户端须先升级以识别 `compacted_through`。

## 本机备份、校验和恢复

~~~text
personal-hub backup create <existing-db> <new-backup-directory>
personal-hub backup check <backup-directory>
personal-hub backup restore <backup-directory> <new-restore-directory>
~~~

| 格式 1 来源 | create / check | restore |
|---|---|---|
| schema 30–34 | 业务数据、BLOB 与引用、变化记录、请求及效果回执、收信状态、邮件原件与地址路由（按版本） | 恢复到新目录，分配新世代并撤销旧会话 |


恢复期间暂停自建投递，核对快照以后已确认的邮件和 R2 暂存。已确认后清理的原件不能从队列找回。详见[自建邮箱恢复](selfhost-mail.md#备份和恢复)。

SQLite Backup API 包含已提交 WAL 状态；快照时点是首笔成功读取。固定快照之后的写入不在备份内。拷贝不设总时限，连续锁等待限 5 秒。长时间快照会延迟 WAL 回收。旧版备份仅在私有恢复副本上迁移。目录 0700、快照/清单 0600；私有准备、拒绝覆盖的安全发布。check 不修改原件，restore 使用实际校验的同一份私有内容。

必须显式选择已有来源和全新目标，目标父目录须存在。恢复后先在新路径执行 `owner status`，重新登录。不要跨世代重发未确认请求。

Windows 示例（由所有者选择实际已存在来源）：

~~~powershell
$sourceDb = '/root/Project/data/personal-hub.sqlite3'
$backupDir = '/root/Project/backups/manual-001'
$restoreDir = '/root/Project/restores/recovery-001'
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh install -d -m 700 backups restores
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub backup create "$sourceDb" "$backupDir"
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub backup check "$backupDir"
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub backup restore "$backupDir" "$restoreDir"
$restoredDb = "$restoreDir/database.sqlite3"
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env "PERSONAL_HUB_DB_PATH=$restoredDb" /root/Project/target/debug/personal-hub owner status
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env "PERSONAL_HUB_DB_PATH=$restoredDb" PERSONAL_HUB_BIND=127.0.0.1:3100 target/debug/personal-hub
~~~

备份包含敏感凭据验证值、业务数据、邮件内容与附件。仅保存在受控私有目录。不得将备份、数据库或密钥提交到 Git。
