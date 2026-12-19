# 邮件合同与只读接入

服务端与网页从 Gmail API v1、Microsoft Graph v1.0 与自建 Mox 纯只读收信。当前合同：**schema 26、全量同步协议 16、模块同步合同 3、冲突 API 1、备份格式 1**。自建 Mox 运维、开户与一次性 `cloud-mail` 迁移见[自建邮箱](selfhost-mail.md)；历史交付与早期记录归档在 Git 标签 `archive/milestone-reports-2026-11`。

## 邮件收信合同

### 来源与保存内容

- 每个 Hub 连接绑定一个原邮箱。邮件身份是 Hub 连接 ID 与来源邮件 ID 的组合。Internet Message-ID 供关联使用。重新授权时核对原邮箱身份。
- Gmail 保存 `format=raw` 的 MIME 字节及实际取得的附件。多标签映射到多个文件夹，单独保存线程 ID。
- Outlook 保存邮件 JSON、正文、Graph `$value` 返回的 MIME 表示，以及 file/item 附件可取得的字节。Graph MIME 表示的 SMTP 原件字节无从保证。
- Mox 保存 IMAP 取得的 MIME 和附件，按文件夹、UIDVALIDITY 和 UID 标识来源。自管部署与开户见[自建邮箱](selfhost-mail.md)。
- 附件可用性由 `availability` 表示，分别为已保存、外部引用、缺失或超限。源提供链接时保留该链接。邮件内容或附件读取失败时记录 `content_complete=false` 和脱敏错误。来源已删除标记 `remote_missing`，已存正文及附件继续可查。
- Hub 已读、标签、归档和跨模块关联写入 `local`。初次导入继承来源已读，后续同步保留 Hub 整理。用户点击标记按钮时，网页单独提交 Hub 的已读修改。打开正文和筛选邮件均不改变已读状态。选择条件即时应用，关键词和精确标签通过查找或回车应用。正文 GET、HTML 预览、原件和附件下载仅用于读取。页内可切换纯文本与 HTML，并可下载 MIME、原 HTML 和已取得附件。

### HTTP 与 MCP

一次性 OAuth 回调校验绑定的授权状态。其余邮件数据 API 校验会话、客户端、世代及协议。浏览器写请求还校验 CSRF。请求键在同一设备内幂等，按对象版本执行更新。

| 功能 | 路由 |
|---|---|
| 配置与邮箱 | `GET /mail/config`，`GET/POST /mail/accounts`，`GET/PUT /mail/accounts/{id}` |
| 授权 | `POST /mail/accounts/{id}/oauth/start`，`GET /mail/oauth/callback` |
| 自建 Mox | `POST /mail/accounts/{id}/hosted/provision` 与 `/hosted/authorize` |
| 阅读 | `GET /mail/folders`、`/mail/messages`、`/mail/messages/{id}/content`、`/mail/blobs/{hash}` |
| 网页 HTML | `POST /mail/messages/{id}/preview-ticket` 申请单次票据，iframe 通过 `GET /mail/preview` 读取沙箱文档 |
| Hub 整理 | `PUT /mail/messages/{id}/local`，通用 `POST /mail/commands` 也支持 annotate |
| 收信 | `POST /mail/accounts/{id}/sync` 需要 `request_id` 和 `confirm:true`。原键重试返回原受理结果。`GET /mail/accounts/{id}/sync` 或 `GET /mail/syncs` 读取各账户最近一次状态 |
| 快照 | `GET /mail/objects/{id}`，读取当前账户、文件夹或邮件快照 |

邮件查询和本地整理工具见 [MCP](mcp.md#邮件工具)。MCP 收信会写入 Hub 邮件和游标，须取得用户明确授权。任务中断保留原游标，下一次明确触发可继续读取。网页离线可读取同步摘要、查找已缓存字段和打开缓存且与当前正文散列相符的内容。标签、归档和关联可保存为本机整理草稿，联网后由用户确认提交。附件下载需要联网。

#### 网页 HTML 和纯文本

HTML 在独立文档中显示，禁用脚本、表单与同源权限。网页用现有会话及客户端证明申请 60 秒单次票据，票据绑定世代、邮件版本及外图选项。沙箱端点重新检查登录会话、客户端撤销和邮件版本。只有邮件主页面允许加载同源 iframe。

HTML 标签、属性、内联样式和链接协议均按允许列表过滤。默认不发送外部请求。用户可对当前邮件开启 HTTPS 图片，重新打开或切换邮件后恢复默认。CID 仅显示与本封邮件已保存附件的 MIME 类型、大小及内容散列匹配的 PNG、JPEG、GIF 或 WebP，每张上限 768 KiB。HTML 预览正文上限为 4 MiB。

纯文本在离线也可用。带 HTML 的已缓存邮件同时保留可主动打开的正文链接，即使提供方已经返回纯文本。在线取得正文后，本机缓存写入失败仍可阅读。

#### 邮件时间顺序与续页

`/mail/messages` 与 MCP `mail_messages` 默认在完整筛选结果中最新优先。发件地址与所属邮箱地址按 ASCII 忽略大小写相同时，优先 `sent_at`；其余优先 `received_at`。主时间缺失时回退另一时间。两个时间都缺失的邮件排在末尾；同一时点按 Hub ID 的 BINARY 升序确定先后。使用 RFC3339 的真实时点和完整纳秒精度，不用字符串、毫秒或当前页重排代替完整排序，也不改写来源时间字段。

模型没有可靠的原邮箱“已发”方向标志，不能根据可改名的文件夹名推断。当前用所属邮箱地址识别本人发件；来源只给别名而未匹配地址时仍按收件规则。列表标明使用“收件”或“已发”时间，详情同时显示两种时间。邮件和首页共享显示时区，默认香港，可在页面状态面板修改。

邮件 `next_after` 是最长 1024 字符的不透明游标，包含首屏全局序号、完整排序键及绑定查询／世代的摘要。调用方必须原样传回，不能传邮件 ID；改变筛选须去掉 `after`。每页在自己的读取事务内核对首屏水位后的变化；如果任何邮件消息或邮箱账户发生变化，返回 HTTP 409 `mail_list_changed`，不混合不同版本的页面。网页保留已有列表并明确提示点击“查找”或“刷新”从最新邮件重新开始；MCP 调用方同样丢弃旧分页、从首屏重读。仅新增同步任务或修改其他模块不会使邮件游标失效。新邮件无论源时间更早还是更晚，都按这一规则处理；没有后台自动翻页或自动写入。

`queries/messages.rs` 在 SQL 完整筛选后流式读取 ID 与排序字段，使用至多 `limit + 1` 个候选的小堆选取页面，再按字节预算加载选中摘要。无需时间索引迁移或新依赖，候选内存随页面上限有界；每次查询仍需检查匹配邮件的时间键，不宣称适合无限规模邮箱。

离线结果在首次查询时从本机快照按同一时间规则排序，并为本次续页保留该结果集合。改变筛选或刷新重新建立集合；离线搜索仅覆盖摘要及版本匹配的已缓存正文。在线续页时断网会从本机副本重新开始并提示，不把服务端游标用于另一份离线副本。迟到结果在会话／查询票据核对后才发布，加载中锁定重复翻页。

### 限额与配置

普通邮件写请求上限 128 KiB。列表目标大小为 1 MiB，调用方根据 `has_more` 和 `next_after` 续读。不可变 BLOB 与入站 MIME 的单个上限为 32 MiB，单附件上限为 10 MiB，每封最多 100 个附件。单封源内容与附件合计上限为 50 MiB。在无法完成一页或一个来源游标的读取时，保留该位置用于复核和重拉。

OAuth 设置见[Gmail 与 Outlook OAuth 只读授权](#gmail-与-outlook-oauth-只读授权)。Gmail 使用 `gmail.readonly`。Outlook 使用委派权限 `offline_access User.Read Mail.Read`。此前已授予更广权限的连接应由所有者在提供方撤销原授权，然后重新连接。新授权会生成适用于当前权限的凭据。真实账号与生产授权由所有者在部署阶段核对。

邮件密钥由服务用户保管，`PERSONAL_HUB_MAIL_KEY_FILE` 指向该用户独占的 32 字节原始密钥。AES-256-GCM 加密凭据，绑定邮箱 ID、提供方与格式。备份原数据库和对应密钥分别保存。

## Gmail 与 Outlook OAuth 只读授权

Google Gmail API v1 与 Microsoft Graph v1.0 邮箱仍由原提供方托管，不依赖 Hub 的 TCP 25。自建域名邮箱部署见[自建邮箱](selfhost-mail.md)。

### 本人配置的最少信息

1. 一个实际可访问的 Hub HTTPS 入口，例如 `https://hub.example.com`。
2. 自己 Google Cloud Web OAuth 应用的 client ID／client secret；自己 Microsoft Entra Web 应用的 client ID／client secret 和账户类型。
3. 在两个应用中登记同一个精确服务器回调：`https://hub.example.com/mail/oauth/callback`。
4. 本人在官方 Google／Microsoft 登录页完成只读授权，再按明确触发同步验证收信与正文。

应用 secret 只写入服务器的受限环境文件，不粘贴聊天，不放 Android APK／浏览器脚本／Git。已有 `PERSONAL_HUB_MAIL_KEY_FILE` 是独立 32 字节服务器加密密钥，保留原文件及私密备份，不因新增提供方重建。环境文件权限应限制为服务管理员可读；Hub 凭据密钥文件遵循服务用户所有者和 `0600` 检查。

### Gmail 设置

在 Google Cloud 项目启用 Gmail API，设置 OAuth consent screen 的受众、品牌和数据访问；创建 **Web application** 类型的 OAuth client。此实现由 Hub 服务器交换授权码、保存和刷新 token，Android 只打开系统浏览器，因此这里不是把 client secret 嵌入 Android 的原生 OAuth client。回调登记为上面的服务器 HTTPS URL。[官方 Web 服务器授权说明](https://developers.google.com/identity/protocols/oauth2/web-server)

申请 `https://www.googleapis.com/auth/gmail.readonly`，用于读取 Gmail 邮件及其实际内容。该权限属于 restricted scope；对外分发和服务器保存受限数据时须按实际用途处理 Google 验证/安全评估要求，本仓库实现不等于应用已获审核。[Gmail 权限定义](https://developers.google.com/workspace/gmail/api/auth/scopes)

External + Testing 只允许已列入的测试用户，最多 100 名；Gmail 权限不属于基础身份例外，测试授权和 refresh token 通常在同意后 7 天过期。长期个人使用也不能假设 token 永久有效；In production 与通过验证是不同状态，未验证警告、用户上限及组织策略仍可能适用。Internal 仅适合所属组织内的账户。[Google 受众、测试与发布状态](https://support.google.com/cloud/answer/15549945)

~~~ini
PERSONAL_HUB_MAIL_GMAIL_CLIENT_ID=replace-with-web-client-id
PERSONAL_HUB_MAIL_GMAIL_CLIENT_SECRET=replace-only-on-server
PERSONAL_HUB_MAIL_GMAIL_REDIRECT_URI=https://hub.example.com/mail/oauth/callback
~~~

生产保持内置 `https://gmail.googleapis.com/gmail/v1`、`https://accounts.google.com`、`https://oauth2.googleapis.com`，不需要设置覆盖变量。开发协议夹具才设置 `PERSONAL_HUB_MAIL_ALLOW_LOOPBACK_HTTP=1` 和三个 `GMAIL_BASE/GMAIL_AUTH_ORIGIN/GMAIL_TOKEN_ORIGIN` 字面回环 HTTP 源，生产不可沿用这些测试地址。

网页或 App 创建 `provider=gmail,config_id=gmail` 的连接，点击授权。Google 同意后回到 Hub 完成一次性 state、PKCE、会话、安装身份、同步世代与账户版本核对；新 token 不可把既有连接悄悄换成另一邮箱。首次启用后明确同步，查看实际邮箱地址和连接状态。

### Outlook 设置

在 Microsoft Entra 注册应用，平台选 **Web** 并登记精确 HTTPS 回调。单个个人 Outlook/Hotmail 邮箱可使用支持个人 Microsoft 账户的应用；组织邮箱还须符合组织 consent 策略。服务器 tenant 可为 `consumers`（个人账户）、`organizations`（组织）或 `common`（应用登记允许的两者），不能用不匹配的账户类型排除本人登录。

使用 delegated `offline_access User.Read Mail.Read`，用于刷新凭据、读取身份和取得邮件、正文及附件。采用 Microsoft 的委派授权码流程。[Microsoft 授权码与 PKCE](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow)

~~~ini
PERSONAL_HUB_MAIL_GRAPH_CLIENT_ID=replace-with-entra-client-id
PERSONAL_HUB_MAIL_GRAPH_CLIENT_SECRET=replace-only-on-server
PERSONAL_HUB_MAIL_GRAPH_TENANT=consumers
PERSONAL_HUB_MAIL_GRAPH_REDIRECT_URI=https://hub.example.com/mail/oauth/callback
~~~

保留正式 Graph 和 Microsoft 登录源的默认值。client secret 到期需在 Entra 建立新 secret 后更新服务器受限配置；不要为便利把 secret 写入连接 URL。创建 `provider=graph,config_id=graph` 连接后完成官方授权，明确信任的组织可能要求管理员同意。

### Android 往返、断开与重新授权

App 用自己的 Bearer 会话发起 `POST /mail/accounts/{id}/oauth/start`，正文 `{"return_to":"android_mail"}`；网页正文保持 `{}`。固定服务器回调完成交换后返回 `dev.personalhub.mail://oauth/complete?authorization=complete|failed`。此 URL 只含结果提示，不传会话、授权码、state、邮箱 token 或秘密。App 回到前台后从正式账户接口重读状态，不能仅信任 URI 中的成功字样。浏览器若未自动唤回，可手动返回 App 再核对。

授权 state 10 分钟有效、仅一次；会话退出/撤销、世代改变、账户修改和错误提供方均不能复用旧 state。模块初始基线未完成前禁止授权。到期前刷新 token，原子更新加密凭据。同步分页、正文或附件读取中途返回 401 时，重新交换 refresh token 后，最多重试对应只读读取一次；刷新失败直接终止该轮，不把失败页当作空结果，也不推进其游标。来源拒绝或撤权后显示需要重新授权，并保留 Hub 已取得的内容和历史记录。

“断开连接”删除该 Hub 连接的凭据并使旧授权状态失效，保留已同步邮件副本、本地整理记录与操作历史。它不宣称替本人撤销 Google／Microsoft 账户里整个应用的外部授权。需要完全撤权时，本人在提供方账户的已连接应用/应用权限页面撤销；随后 Hub 同步会反映失效。重新连接使用同一 Hub 账户和同一原邮箱。此前若已授权写入，先在提供方撤销旧授权，再从 Hub 申请只读权限。

### Gmail 标签、线程和同步

Gmail 邮件 ID 是账户内消息身份，`thread_id` 单独保存；同线程多封邮件不合并成一个对象。源 `labelIds` 映射多项 `folder_ids`，不覆盖 Hub 自己的 `local.tags`。无 TRASH/SPAM 的邮件额外属于 Hub 虚拟 `ALL_MAIL` 视图。

首次列出所有消息（含垃圾邮件与垃圾箱），完整跟随 page token；记录全量遍历前的 history baseline 并补齐期间变化。后续跟随 history 分页并按最新消息读取应用标签和正文；history 404 触发完整重新对账。单封非致命拉取失败时记录首错并继续拉取其余邮件，只有整轮全部成功才推进 `history_id` 游标（本轮存在失败时保留原游标，已落盘邮件保留并于下次幂等去重）；遇到授权失效等致命错误立即中止。缺失 ID 再次读取确认 404 才标记来源缺失，不删除已保存正文和本地整理记录。[Gmail 同步合同](https://developers.google.com/workspace/gmail/api/guides/sync)

同步保留最多 100,000 个身份／2,000 页／128 MiB 元数据一轮，MIME 逐封处理；超限明确失败且不推进完成游标。单封原始 MIME 32 MiB、单附件 10 MiB、最多 100 个附件及原件+附件等 50 MiB 上限仍适用。保存 Gmail `format=raw` 的实际 MIME 字节和其他响应元数据；不将 MIME 的 base64 字符串再次存进 raw JSON。MIME 解码使用 `mail-parser`，中文头部、地址组、实际附件和必要回复头保留；源未给出的 Bcc 不推测补造。

Graph 递归读取文件夹并使用逐文件夹 delta。失效 delta 会重新对账，邮件使用 immutable ID 追踪。单封非致命拉取失败时记录不完整状态与首错并继续拉取同文件夹其余邮件及后续文件夹；某文件夹无失败邮件时处理完该文件夹即立即落盘其 `delta_link` 游标，含失败邮件的文件夹不推进游标，整轮结束若存在失败则返回首错标记为 `failed`；致命错误（如授权失效、本地操作失败或 delta 过期）立即中止。`$value` 的 MIME 表示由 Graph 生成。[Graph delta](https://learn.microsoft.com/en-us/graph/api/message-delta?view=graph-rest-1.0)、[immutable ID](https://learn.microsoft.com/en-us/graph/outlook-immutable-id)

### OAuth 验证边界

源码测试与受控 OAuth/REST 服务使用合成地址、独立数据库和实际 MIME/附件。配置模板和隔离协议测试不能证明真实 Google/微软应用已获授权、真实同步已成功或生产已经部署。真实本人登录与生产授信仍是部署上线阶段的输入；真实授权前不读取现有邮箱。

## Schema 24 数据切换

本切换方案以已验收的 schema 23 为回退点。schema 24 采用新数据库、新世代和独立接入身份。旧库、旧备份、原邮件密钥、Mox 数据和客户端记录按原保存位置保管。

### 首发与回退

1. 在独立安装前缀选定尚未被使用的 SQLite 路径。初始化 schema 24 数据库及所有者凭据，记录新库世代。验证新库、备份目录和旧库的路径各自独立。
2. 用 schema 23 版本核对旧备份。需要浏览旧体验数据时，用同版本恢复到私有副本并接入。保留旧原件与对应密钥。新版本遇到已经初始化的旧 schema 时，应在执行任何迁移或启动恢复工作前退出，提示选新路径。
3. 在新世代重新绑定网页客户端及 MCP，按需重新授权 Gmail、Outlook 或连接原 Mox 账号。先验证收信、内容与本地整理，再切换入口。回退切回原版本、配置和旧实例，切换期间创建的新数据依然留在新库。

### 库、历史与恢复

schema 24 的邮件对象仅包含账户、文件夹和消息。新库初始化可在同一事务内执行既有建库迁移和新的邮件表迁移。旧库含有指向邮件对象的全量同步记录、请求和效果回执、冲突、来源身份与凭据。删除历史对象或逐项修改回执会改变原版本的全量回放和完整性结论。新版本不在旧库上执行这类转换。

备份容器仍采用格式 1，当前服务端可校验和恢复 schema 24、25 和 26 的备份。恢复时校验同步历史、邮件引用、已保留内容的散列和长度、收信请求及开户记录，恢复为新世代并重新授权客户端。Mox 数据、证书与独立邮件密钥各自备份。旧版备份包括早于 schema 23 的历史格式，由支持对应 schema 的旧版工具检查和恢复。

默认首发从空库开始。如果要保留旧的非邮件业务数据，先用旧版从经验证的备份生成显式导出，再将带来源摘要的领域数据导入新库。必须核对日程的项目和子任务关系、循环规则、记账的金额和关联、资料记录与文件摘要、密码库密文及加密头的匹配，以及跨模块 ID。指向旧邮件的关联单列给所有者核对。导入前后比较记录数、业务聚合、引用及文件散列。旧同步游标、会话和未确认回执继续留在旧世代。导入工具在有实际带入范围时独立实现和验收。

### 客户端与协议

- 全量协议升为 16，模块协议升为 3。网页在新协议使用独立 IndexedDB 名称。原有缓存、草稿、冻结请求与旧客户端凭据由旧网页按原世代保留，旧版可以导出留存操作。切换路径不复制这些请求到新世代。
- MCP 为新版本配置新的本地状态目录，由新目录建立身份、快照与游标。旧 MCP 日志留存，旧版可按原绑定核对未知请求。新版加载旧格式时拒绝写入原日志。
- 五个现有 Android APK 共用全量协议 15 和模块协议 2 的严格检查，版本切换后都会进入不兼容状态。原本机数据和冻结操作仍由 App 保管。Android 的实现和打包留到下一批。

### 收信与本地状态

每次显式收信由账户、客户端和请求键绑定，账号至多有一个运行中的拉取。同键重试核对原受理请求。进程中断后，持久状态标记为中断，仍可查看历史结果。获得明确授权后可沿最后完成的游标重新拉取。Graph 按已完成文件夹即时持久化 `delta_link` 游标，Gmail 与自建 Mox 在整轮无失败时才推进游标／完成清理；单封非致命错误不会丢失已成功落盘的邮件或已完成文件夹的游标，已经写入的内容按来源身份幂等去重。普通基线读取和 ACK 无需触发收信。

新邮件首次入库继承源已读值到 `local.read`；后续拉取只更新来源字段，保留 Hub 已读、标签、归档和关联。网页只在手动切换时单独写入已读状态。正文 GET、下载和 HTML 预览均为读取。Mox 保持 `EXAMINE` 和 `BODY.PEEK[]`。

切换机制已在隔离库覆盖旧库与旧备份拒绝且原摘要保持、全新世代、恢复、五个范围版本检查、旧客户端持久状态留存，以及收信重放、失败游标与重启恢复。
