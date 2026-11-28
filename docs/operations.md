# 运行、页面与备份

当前合同：schema 23、全量同步协议 15、模块同步合同 2、邮件规则 3、冲突 API 1、备份格式 1。Linux 的安装、启动、升级、备份恢复、诊断及 systemd／Caddy HTTPS 模板统一见[安装与部署](deployment.md)。首页 `/` 提供五模块入口与[统一搜索](search.md)，实际隔离验证记录见[固定清单](history/30-web-product-progress.md)。真实域名、TLS 和邮箱授权需部署时配置。

本文件维护当前操作与 API 入口。产品取舍见[产品范围](01-product-scope.md)，数据权威和持久合同见[架构](02-architecture.md)，开发与隔离验证见[开发指南](development.md)。历史报告中的命令与版本代表当时状态。

正式模块名称为**日程、记账、资料、邮件、密码库**；日历是日程的视图。五模块的云服务器＋网页主要操作闭环已交付，包括日程项目／时期、子任务、多执行时段和重复待办。完整边界见[产品范围](01-product-scope.md)。`time`、`finance` 目录和既有 URL 保持。

网页的已确认快照、本机多草稿、未知请求及静态外壳分开保存。离线草稿联网后明确打开核对才提交，记账不会自动入账；未缓存范围不可用。使用与边界见[网页本地草稿与离线使用](web-offline.md)。

## 本地 AI / MCP 接入

本机 AI 经 stdio 启动 Personal Hub 适配器。Windows 直接运行 personal-hub.exe，Linux 使用 personal-hub。适配器和浏览器访问同一 HTTPS 域名，开发实例也可使用回环 HTTP。先用访问密钥执行一次 `mcp login`，程序自动保存程序会话。配置、87 个工具（只读配置发现 37 个）、独立状态、只读开关、完整基线及原请求重试见[MCP 合同](mcp.md)。

## Windows 本机试用

以下示例使用 `/root/Project/data/key-preview/personal-hub.sqlite3`，只监听 `127.0.0.1:3001`；不表示该实例当前正在运行。已有此路径时先核对其归属和所有者状态，不覆盖数据。启动后从[首页](http://127.0.0.1:3001/)进入五模块，也可直接打开 `/calendar`、`/finance`、`/materials`、`/mail` 或 `/vault`。

首次使用时，在实例主机的交互式 PowerShell 终端执行以下命令。`owner init` 只用于尚未初始化所有者的库；已初始化时使用原访问密钥，不重复初始化。若目标服务已运行，不再启动第二个进程。启动前核对端口空闲。

~~~powershell
$previewDb = '/root/Project/data/key-preview/personal-hub.sqlite3'
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh install -d -m 700 /root/Project/data/key-preview
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env "PERSONAL_HUB_DB_PATH=$previewDb" /root/Project/target/debug/personal-hub owner init
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env -u PERSONAL_HUB_PUBLIC_ORIGIN "PERSONAL_HUB_DB_PATH=$previewDb" PERSONAL_HUB_BIND=127.0.0.1:3001 /root/Project/target/debug/personal-hub
~~~

`owner init` 生成带前缀的 256 位随机访问密钥，仅在命令提交成功后向本机终端显示一次。直接复制整串到页面的「访问密钥」输入框，并由所有者保管。避免录制终端或将密钥重定向到日志。服务端只保存验证值。网页刷新和模块切换共用 Cookie 会话，各领域页面分别维护自己的同步上下文。

## 本机密钥管理与旧库转换

管理命令均要求显式 `PERSONAL_HUB_DB_PATH`。将上例可执行文件后的参数替换为所需命令。

| 命令 | 作用 |
|---|---|
| `owner status` | 打开选定库并报告密钥状态。首次打开旧库会应用 schema 迁移 |
| `owner init` | 为尚无所有者的库生成密钥 |
| `owner convert` | 在旧账号留下待转换标记的库生成首把访问密钥 |
| `owner rotate` | 更换密钥、撤销全部会话、保留原同步上下文与收据 |
| `owner revoke-all` | 撤销全部会话，继续使用同一密钥登录 |
| `device revoke <client-id>` | 永久撤销指定同步上下文与直接会话，保留历史 |

切换已有账号密码实例前，核对实际监听、PID、可执行文件和精确数据库路径。获得该实例的切换授权后，先对选定库执行下文的 `backup create` 和 `backup check`。确认旧版本进程已停止，再用新版本对同一明确路径执行 `owner convert`。随后以新版本启动，在原浏览器源和 MCP 状态目录用新密钥重新登录。原库转换保留世代、客户端、游标、业务数据和原收据。恢复备份使用下文的独立换世代流程。

网页退出撤销当前会话。普通重新登录继续使用 IndexedDB 和 MCP 私有目录中的原上下文、游标及未确认请求。网页会话绝对／闲置期限为 30／7 天，MCP 为 90／30 天。网页「重新接入此页面」用于上下文永久撤销、恢复换世代等需要明确新身份的情况，先归档旧状态供核对。MCP 此时使用新状态目录。两端都保留旧未知结果供核对。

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
- “新建待办”在同一提交中保存标题、最多 32 个可选执行时段和可选截止信息，截止明确选择“不设置 / 仅日期 / 具体时间”。日历和清单都打开同一待办 ID、版本；编辑时标题、时段、截止、完成状态和独立完成时间一次保存，删除须确认。日期型包含截止当天；时间点到点即逾期，IANA 输入复用明确的 DST 缺口/折叠处理。多时段与旧完成时间边界见[执行时段合同](time-execution.md)。
- 待办清单由服务端按完成状态、截止分类与计划安排使用 AND 组合筛选。今日包含今天已到点的未完成项，故与“逾期”有交集；逾期只含未完成项，未来指今天之后。分类依据的服务器 as_of、今天和显示时区在页面可见；每分钟、回到页面或手动刷新更新，编辑期间保留当前依据。今日计划按真实重叠判断，包括今天较早结束及跨午夜进入今天的区间；未安排只表示计划为空，过去的计划仍保留。没有隐藏改时接口。
- 月/周/议程按所选类别和关键词展示事件、待办计划和截止标记，不受清单筛选影响；日期型保持公历日期，时间点按显示时区归日。完成保留计划与截止；清除计划只移除计划投影，清除截止只移除截止投影，删除则所有入口消失。计划是准备执行的时段，截止是最晚完成信息，二者均不代表实际工时或完成时间。
- 版本冲突保留当前表单，可明确“载入最新版本”再编辑。500、网络失败或无法核对的回执会保留原请求。重新登录、刷新或回到页面后，可用“重试原请求”沿用原键和正文。未确认时页面暂停新写入。
- 恢复后的新上下文可以查看数据，保存前须点“重建恢复基线”。页面处理并确认全部类型和删除标记。基线确认响应中断时，再点该按钮会核对本地已保存的游标并继续。世代变化或登录失效会保留原请求供核对。

## 资料入口

同一服务 `/materials` 提供笔记、文件、书签、分类标签、组合搜索、有限关联及手动冲突。正文／备注最多64KiB，单文件最多32MiB；文件字节只经在线认证接口上传下载，离线保留独立文本与元数据草稿。删除产生永久墓碑，历史引用的文件仍随备份保留。正式API与完整合同见[资料](material.md)。

## 记账入口

打开同一服务的 /finance，使用同一访问密钥登录。账户、周期计划与手动入账、全部账单、月汇总／预算及 API 见[记账使用与接口](finance.md)。日程与记账页面都处理完整恢复基线，登录会话跨页保持，同步上下文分别持久保存。

## 配置与健康

邮件的 `/mail` 网页、正式 API 与适配器已实现，已通过必要隔离验收，尚未连接真实邮箱。配置为可选项；未设置邮件密钥不妨碍其他模块启动，`GET /mail/config` 返回 `graph`、`gmail`、`hosted`、`hosted_domains`、`hosted_provisioning`、`cloud_origins`、`credentials_ready`，未就绪时拒绝新授权和需要凭据的远端调用。

| 配置/行为 | 当前语义 |
|---|---|
| PERSONAL_HUB_BIND 未设置 | 127.0.0.1:3000 |
| 显式监听 | 仅回环数字 IP:端口；IPv6 用 [::1]:3000；端口 0 由 OS 分配 |
| PERSONAL_HUB_DB_PATH 未设置 | 启动目录下 data/personal-hub.sqlite3 |
| 自定义数据库 | 管理命令和服务必须传入同一路径 |
| PERSONAL_HUB_PUBLIC_ORIGIN | 未设置仅回环 HTTP 开发；设置时须精确 HTTPS origin，无路径/凭据/查询，启用 Secure Cookie |
| 相对/含空格路径 | 按启动目录解析，保留完整路径 |
| 正常启动 | 配置 → 打开/迁移数据库 → HTTP；重复启动保持世代、不重跑迁移 |
| 失败/退出 | 无效配置、打开或监听失败退出 1；Ctrl+C 正常退出 0 |
| 配置来源 | 进程环境；不加载 .env，不更改父进程或系统设置 |
| 日志 | 生命周期、路径、版本；不记录业务正文、凭据、认证头或摘要 |

邮件配置由同一服务的进程环境读取，不读取 `.env`，不自动生成生产凭据密钥：

| 变量 | 用途 |
|---|---|
| `PERSONAL_HUB_MAIL_KEY_FILE` | 独立 AES-256-GCM 密钥文件的绝对路径；32 个原始字节、普通文件、服务用户所有、0600，拒绝符号链接和组／其他用户权限。单独安全备份，不能提交 Git |
| `PERSONAL_HUB_MAIL_GRAPH_CLIENT_ID`、`PERSONAL_HUB_MAIL_GRAPH_CLIENT_SECRET` | 已注册 Microsoft 应用的服务端配置；不要放入前端或命令日志 |
| `PERSONAL_HUB_MAIL_GRAPH_TENANT` | 默认为 `common` |
| `PERSONAL_HUB_MAIL_GRAPH_REDIRECT_URI` | 注册的 HTTPS 回调，路径必须为 `/mail/oauth/callback`，无查询或片段 |
| `PERSONAL_HUB_MAIL_CLOUD_ORIGINS` | 逗号分隔的已批准 HTTPS 邮箱 origin；网页只能选择这里的服务 |
| `PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_ORIGINS` | 可选的额外附件 origin 白名单 |
| `PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_BASE` | 可选附件 URL 前缀，origin 必须获准；默认使用邮件服务正式 `/api/oss/{key}` 路由，无猜测回退 |
| `PERSONAL_HUB_MAIL_ALLOW_LOOPBACK_HTTP=1` | 仅开发显式允许带端口的数字回环 HTTP。Graph 的 `PERSONAL_HUB_MAIL_GRAPH_BASE`、`PERSONAL_HUB_MAIL_GRAPH_AUTH_ORIGIN` 覆盖也只能在此模式指向回环；生产固定官方来源 |

先配置密钥和提供方，再从 `/mail` 创建账户。Graph 点击授权后走 code＋PKCE，浏览器回调到固定路径并返回 `/mail?authorization=complete` 或 `failed`；cloud-mail 登录后选择远端账户，密码不持久保存。页面不接触客户端密钥、刷新令牌或服务器加密密钥。完整权限、API 形状和限制见[邮件合同](mail.md)。

同步、保存远端草稿、已读／移动／删除和发送都经明确的操作队列；保存 Hub 草稿不发送邮件。发送正文最多 64 KiB，最多 10 个、每个 2 MiB 附件。Graph/Gmail 支持远端草稿复用；Gmail 保留多标签，归档只移除 INBOX，添加用户标签不清空其他标签。Hosted 草稿保存在 Hub，原件/附件与已读/移动操作由 Mox 支持；cloud-mail 不提供远端草稿、移动、未读及原始 MIME、抄送／密送。接受仅表示服务接受；unknown 必须核对，重启不自动重发。离线仅编辑本地草稿／整理、阅读已缓存的精确版本正文；附件下载、上传和授权需要联网。最近 20 封正文缓存合计 8 MiB，不是完整备份。

自定义实例：

~~~powershell
$dbPath = '/root/Project/data/selected.sqlite3'
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env "PERSONAL_HUB_DB_PATH=$dbPath" PERSONAL_HUB_BIND=127.0.0.1:3100 target/debug/personal-hub
~~~

此时浏览器访问 http://127.0.0.1:3100/calendar。另一新进程可验证这个实例的健康：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh curl --noproxy 127.0.0.1 -fsS -i http://127.0.0.1:3100/health
~~~

GET /health 保持 200、application/json、精确 15 字节 {"status":"ok"}，仅表示进程存活。

Linux 服务器的部署模板使用 PERSONAL_HUB_BIND=127.0.0.1:3000，并设置 PERSONAL_HUB_PUBLIC_ORIGIN=https://hub.example.invalid（用实际域名替换）。DNS 指向服务器 IP，TLS 反向代理使用该域名的可信证书并保留原 Host 和 Origin。代理限制请求大小并对会话接口禁用缓存，明文后端仅在服务器回环监听。网页登录与 MCP 登录的 Host 和 Origin 必须与配置的 HTTPS 入口匹配。生产域名和代理由部署时配置。

Gmail 使用 `PERSONAL_HUB_MAIL_GMAIL_CLIENT_ID`、`_CLIENT_SECRET`、`_REDIRECT_URI`，服务器完成 Google Web OAuth；Outlook/Gmail 的 scope、Testing 限制和最少配置步骤见[OAuth 配置](mail-oauth.md)。App 只接受固定 `return_to:"android_mail"`，回跳不包含 token/state/code，并从正式接口重新核对账户状态。断开仅删除 Hub 连接凭据和授权状态，不撤销提供方账户里整个应用的授权。

Hosted 连接使用固定 `PERSONAL_HUB_MAIL_HOSTED_*` 管理员配置，部署、回环 IMAP/WebAPI、DNS/TLS 模板、开户重连及两份权威备份见[自建邮箱运行](selfhost-mail.md)。Mox 拥有 SMTP 原件与持久投递队列；Hub 的 `accepted/smtp_queued` 表示邮件已交给队列，`smtp_deferred` 是暂时失败，`confirmed/smtp_delivered` 仅表示下一跳接受，`smtp_failed` 可包含部分收件人已收到的情况。Sent 副本不能证明投递；Hub unknown 不自动重新提交 Send，已在 Mox 的同一队列项仍按 SMTP 重试。

## 正式业务与同步

先登录，再 GET /devices/me，取得并固定 sync_generation；响应含 sync_protocol=15、acknowledged_cursor、baseline_required。所有 /vault/*、/mail/* 业务接口、/materials/*、/todo-series/*、/finance/*、/events、/event-series、/calendar/resolve-time、/todos、/projects、/sync/* 及搜索／引用接口均需认证和两个唯一请求头；邮件 OAuth 回调按一次性 state 核对授权：

~~~text
X-Personal-Hub-Generation: <已固定世代>
X-Personal-Hub-Sync-Protocol: 15
~~~

认证/撤销先于世代，世代先于协议、解析、版本、游标和缓存。协议 14 及更早客户端返回 409 sync_protocol_upgrade_required，不能跳过资料、邮件或密码库密文权威后确认完整流。全部类型共享全局序号、游标和恢复基线。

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
| POST /todos | request_id、id、base_version=0、title；可选 deadline、plan、relations（省略/null 表示无），一次原子创建 |
| GET /todos | 保留 status=all/incomplete/completed、due=all/today/overdue/future/none；plan=all/today/none，可选 project_id/parent_id；使用 due 或 plan 须显式 time_zone，返回同一 reference |
| GET /todos/{id} | 当前完整待办权威；未知或已删除为 404 todo_not_found |
| PUT /todos/{id} | 旧 request_id、base_version、title、completed、deadline（必填，可 null）；保留当前计划，拒绝 plan 字段 |
| PUT /todos/{id}/details | request_id、base_version、title、completed、deadline、plan；后二者必填、可 null，完整原子编辑 |
| PUT /todos/{id}/plan | request_id、base_version、plan（必填，可 null）；设置、改期或清除一个定时计划 |
| PUT /todos/{id}/deadline | request_id、base_version、deadline（必填，可 null）；设置、转换或清除 |
| PUT /todos/{id}/title | request_id、base_version、title |
| PUT /todos/{id}/completion | request_id、base_version、completed: true/false |
| DELETE /todos/{id} | request_id、base_version；有子任务时阻止 |
| GET/POST /projects、GET/PUT/DELETE /projects/{id} | 项目／时期的日期、父级与详情管理，见[日程关系合同](time-projects.md) |
| PUT /todos/{id}/relations | request_id、base_version、完整 relations（可 null） |
| PUT /todos/{id}/organized-details | 完整待办详情及 relations（必填、可 null），同一版本原子保存 |

事件 data 为 title、可选 description/location、带类型的 time。定时使用明确偏移/Z，持久化和返回统一为纳秒位固定 9 位的 UTC Z；事件时区用于本地输入/编辑，显示时区用于投影。全天独立保存 [start_date,end_date)，不伪装为 UTC 零点。查询包含单次与重复的全部实际重叠项；最多 1000 活系列、50000 候选/例外检查，以及事件、截止投影和计划投影合计 10000 项（同一待办双角色计两项）；待办清单也最多 10000 项，超限明确报错，无隐式截断。原事件规则、身份和排序见[重复事件协议](history/16-recurring-events.md)。截止严格形状为 {"type":"date","date":"2026-10-26"} 或 {"type":"instant","at":"2026-10-26T10:00:00.123456789Z","time_zone":"UTC"}；清除后快照省略 deadline，以保留旧历史形状。新筛选排序为显示日期、日期型先于时间点、规范 UTC 时间点、ID BINARY，无截止最后；旧 status-only 查询继续按 ID 排序。计划严格形状为 {"start_at":"2026-10-26T09:00:00.000000000Z","end_at":"2026-10-26T10:00:00.000000000Z","time_zone":"UTC"}；固定纳秒、UTC 结束严格晚于开始、真实重叠查询。plan=today 优先按开始 UTC、结束 UTC、ID BINARY 排序，其他筛选保留原排序。完整边界见[计划合同](history/18-todo-planning.md)。

categories 为逗号分隔的 events、todo_plans、todo_deadlines 任意非重复组合，none 单独表示全部关闭，省略表示全选。q 最多 256 UTF-8 字节，无 NUL；Rust Unicode 首尾空白忽略，内部空白保留；字面子串、仅 ASCII 大小写不敏感，不做 Unicode 规范化或分词。范围、类别和 q 服务端 AND 组合，匹配在结果限额之前执行；重复实例用最终有效文字和实际改期位置。未选事件不展开重复系列，已选时即使关键词无结果也保留实际工作预算。查询拒绝未知、重复、非法百分号/UTF-8 和超过 2048 原始字节的参数串。省略新参数保留原数组、排序和响应含义；同步始终是完整流。

恢复共用原 series_requests、系列版本及全局历史。不存在例外/用新键重复恢复为持久 409 exception_not_found；旧版本为 version_conflict；父删除为 series_deleted。同键相同恢复只重放首次结果，旧取消/修改键也保持首次收据，不能换成恢复含义。恢复不会建立新系列、事件或独立例外游标。

写入成功返回 200 和对应快照、sequence。新键同状态仍 version+1；同键同规范内容重放首次收据，同键不同内容为 409 idempotency_key_reused。版本竞争只有一个成功；删除留下永久标记，新键不能复活。系列、单次事件、待办、旧记录的 ID/幂等命名空间隔离；系列和单次操作共享系列 version，每次都原子推进。状态、变更、版本、收据、序号同事务提交。

程序访问使用 POST /auth/login（`access_key`、`program:true`）取得不透明 session_token 与独立 client，后续以 Bearer 发送，重登时带原 client 恢复同一幂等空间。`mcp login` 自动管理该流程，原始密钥只在登录请求正文中传输。

网页登录提交 `access_key`，program 缺省 false，返回 HttpOnly Cookie。GET /auth/session 返回会话绑定 csrf，POST /auth/client 由已登录页面建立／恢复独立同步上下文。后续使用 Cookie、X-Personal-Hub-CSRF，以及独立上下文的 X-Personal-Hub-Client / X-Personal-Hub-Client-Proof。恢复证明必须配合有效会话。POST /auth/logout 撤销会话。

每个客户端逐页按 sequence 应用所有类型/删除标记，持久保存后 POST /sync/ack {"cursor":next_cursor}，再用 next_cursor 继续；不能拿 high_watermark 跳页。终端键为（类型，ID）。远端快照不能覆盖本地未上传修改。旧 /sync/push 只服务独立 record 载体，不是全部业务通用写入口。

`GET /sync/changes` 的 `limit` 默认 100、范围 1–200，只限制最多条数，不保证固定页长。每页以包含响应外壳和 JSON 转义的 1 MiB 为字节预算；首个历史项单独超过预算时仍完整返回，保证游标可前进。短页仍可能 `has_more:true`，须按返回的 `next_cursor` 继续，直到 `has_more:false`。`baseline_seen_cursor` 只覆盖实际返回项，ACK 只确认已持久应用的内容。密码库 `GET /vault/items` 也使用包含外壳的 1 MiB 预算，须按 `has_more`／`next_after` 翻页，密文不截断。

上述全量端点继续服务网页和 MCP。五个独立 Android App 使用 `sync_scope` 程序身份及 `/sync/modules/{scope}/changes`、`ack`；模块合同 2 允许全局序号缺号，并冻结尚未确认的页面区间，不能用旧全量解析器接入。完整请求头、初始基线、空页与丢 ACK 恢复见[客户端合同](native-clients.md)。备份恢复后每个 App 使用新身份，保留旧草稿／未知请求供核对，只重建本模块基线。

同一对象的不同字段、同字段增补或删除与编辑竞争均持久保留候选，由用户手动选择。网页底部“并发修改待确认”可比较共同旧值、本地、冲突时及当前服务端值，并展开“查看原操作”。决定先保存，提交时校验查看版本。逐项选择支持待办、单次事件、账户、普通交易，关联字段成组选择。API、决定重试和另建条件见[完整合同](26-owner-access-sync-design.md)。

页面源码按 web/time、web/finance、web/vault、web/mail 组织，由正常二进制内置；需要支持 ES modules、BigInt、IndexedDB 和 Web Locks 的浏览器，无额外前端服务或构建系统。静态壳和领域本机草稿支持有限离线使用，重连不自动提交；具体见[离线合同](web-offline.md)。密码库需要安全上下文的原生 Web Crypto，入口为 `/vault`，使用、API和主密码边界见[密码库](vault.md)。
项目／时期与子任务从日程页“项目／时期”和任务详情进入。日期不推移任务；完成各自独立，删除前须明确移动或解除引用，不级联丢失任务。完整日期、层次、归属／关联、API 与限制只在[日程关系合同](time-projects.md)维护。

## 本机备份、校验和恢复

~~~text
personal-hub backup create <existing-db> <new-backup-directory>
personal-hub backup check <backup-directory>
personal-hub backup restore <backup-directory> <new-restore-directory>
~~~

| 格式 1 来源 | create / check | restore |
|---|---|---|
| schema 4 | 精确旧结构、记录/设备/日志/收据/序号严格检查 | 同一已验证私有副本升级至 23，待办、事件、系列为空 |
| schema 5 | 再检查待办规则、历史和幂等一致性 | 私有升级至 23，待办保留，事件和系列为空 |
| schema 6 | 再检查全部单次事件时间/历史/幂等 | 私有升级至 23，旧业务保留，系列为空 |
| schema 7 | 再检查系列、规则、单次状态和所有转换/收据 | 私有升级至 23，保留无截止的旧待办及其历史 |
| schema 8 | 再检查截止规范、每次转换、清除/删除和旧详情收据 | 私有升级至 23，保留无计划字段的旧状态与历史 |
| schema 9 | 再检查计划规范、独立清除、完整转换、当前/历史及新旧收据；禁止新增恢复操作 | 私有升级至 23，旧操作与收据原文保留 |
| schema 10 | 同布局，允许并严格核对 restore_instance 前态/成功/冲突 | 私有升级至 23，日程权威与历史完整保留，记账为空 |
| schema 11 | 新增记账整数金额、永久端点、全局时序重放、日末余额、投影、成功/冲突/零差额收据严格校验 | 私有升级至 23，记账保留，周期账单为空 |
| schema 12 | 再核对月规则、稳定账期、跳过/确认事实、首次与当前交易关联，以及全部多快照和无变更收据 | 恢复日程与五种记账权威，建立新世代 |
| schema 13 | 再核对旧账号、会话/登录限制、冲突候选、决定及结果与原收据/历史的一致性 | 升级至 23，旧账号须在恢复副本上执行 `owner convert` |
| schema 14 | 核对密钥验证值、会话 epoch、限速及原业务和冲突状态 | 保留密钥状态，撤销全部会话和客户端，重建完整基线 |
| schema 15 | 再核对项目、任务关系与全局历史引用水位，重放成功／冲突收据并校验无循环、无悬空和删除约束 | 保留关系，撤销旧会话和客户端，重建当前全部类型完整基线 |
| schema 16 | 再核对多执行时段与独立完成时间、旧操作及完整候选 | 保留各时段和原精度，旧历史不改写 |
| schema 17 | 再核对重复待办模板、不可变发生来源、跳过与物化收据 | 旧模板、实例及历史保留，追加空密码库和邮件表 |
| schema 18 | 再核对密文头／条目外壳、头关联、全局历史、请求收据及专用冲突决定 | 保留实际密文和所有包装历史，使用备份对应主密码解锁；服务端不验证 AEAD 标签；升级至 23 后邮件与资料表为空 |
| schema 19 | 再核对邮件五种快照、实际 BLOB 的 SHA-256／长度／引用、用户与外部效果收据的历史重放、来源映射／游标／草稿链接／发送声明及凭据信封结构 | 保留实际邮件、MIME、附件及操作历史；凭据保持加密，对应密钥须单独提供；未知发送不会因恢复而重发 |
| schema 20 | 再核对三种资料对象、不可变文件BLOB摘要／长度、历史引用及原收据重放 | 备份包含实际文件字节，删除墓碑不清除历史文件 |
| schema 21 | 邮件请求记录保存规则版本；旧收据按原 To 校验，新的 Graph 发送允许 To／Cc／Bcc 任一非空 | 原请求、收据和同步序号保留；恢复生成新世代，撤销旧会话和客户端；按每条记录的规则版本重放；来源阶段为协议 14，当前恢复目标采用全量 15／模块 2 |
| schema 22 | 客户端范围、固定基线目标及模块历史索引；严格核对模块身份的已投递页、ACK与跨域历史 | 来源阶段使用全量协议 14／模块合同 1；当前恢复目标采用 15／2 并撤销旧端，新的各模块身份只建立自己的基线，原业务／请求／收据不改写 |
| schema 23 | 规则 3、新提供方、可选线程/Bcc、Hosted 开户恢复封套与来源游标严格核对；旧规则 1/2 按原版重放 | 全量协议 15、模块合同 2；保留原回执和实际内容；Hosted 还须单独恢复 Mox 原件/队列及原 mail key |
| 其他/未知 | 拒绝 | 拒绝 |

SQLite Backup API 包含已提交 WAL 状态；快照时点是首笔成功读取。固定快照之后的写入不在备份内。目录 0700、快照/清单 0600；私有准备、拒绝覆盖的安全发布。check 不迁移或修改原件，restore 使用实际校验的同一份私有内容。

必须显式选择已存在来源和新目标，目标父目录须存在。恢复在新路径建立新世代，撤销全部会话和旧客户端，并清零确认。先在明确的恢复库路径执行 `owner status`。按状态使用 `owner init`、`owner convert` 或备份对应的访问密钥。有效密钥遗失时在本机执行 `owner rotate`。网页登录后明确「重新接入此页面」，MCP 选新状态目录登录，从零完成全类型基线。旧世代候选只供核对。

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

按 `owner status` 的结果完成本机密钥接入，再在 3100 登录，明确重新接入并点击「重建恢复基线」。备份是完整本地敏感制品，含验证值、同步与冲突内容，以及实际邮件 JSON、正文、MIME 和附件；摘要用于检测损坏，备份容器本身没有加密。邮件凭据和密码库内容保持各自密文形状，邮件服务器密钥文件不在备份内。无密钥可检查凭据信封结构，不能解密或验证其 AEAD 标签；恢复邮箱连接需要另行提供原密钥，或在配置新密钥后重新授权。恢复撤销旧会话并换世代，旧 OAuth state 不可继续使用。详细文件与失败边界见[历史阶段 4 报告](history/12-backup-restore-foundation.md)，当前迁移与认证边界见[认证合同](26-owner-access-sync-design.md)和[邮件合同](mail.md)。
