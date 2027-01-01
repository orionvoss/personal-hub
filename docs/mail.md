# 邮件合同与只读接入

外部邮箱只读接入，自建邮箱由 Hub 收件，整理操作仅修改 Hub 数据。存储约束见[运行指南](operations.md)。

## 邮件收信合同

### 来源与保存内容

- 每个外部邮箱连接绑定一个原邮箱。邮件身份是 Hub 连接 ID 与来源邮件 ID 的组合。Internet Message-ID 供关联使用。重新授权时核对原邮箱身份。
- 网页的邮箱选择器和邮箱设置按 Gmail、Outlook、自建邮箱分组。旧 `hosted` 记录归入自建邮箱，可查看或主动彻底清理。分组标题仅控制展开和收起。选择器默认展开当前邮箱所在组，可按名称或地址跨组搜索，清空搜索后恢复原展开状态。
- Gmail 保存 `format=raw` 的 MIME 字节及实际取得的附件。多标签映射到多个文件夹，单独保存线程 ID。
- Outlook 保存邮件 JSON、正文、Graph `$value` 返回的 MIME 表示，以及 file/item 附件可取得的字节。Graph MIME 表示的 SMTP 原件字节无从保证。
- 自建邮箱由 Email Worker 主动投递，按 SMTP 信封收件人接收。保存原始 MIME、真实信封、接收时间和投递标识。见[自建邮箱](selfhost-mail.md)。
- Gmail 和自建邮箱共用 `mail-parser` 的 `full_encoding` 功能，按 MIME 声明解码 UTF-8、GB2312、GBK、GB18030、Big5 等字符集。升级不会重新解析已入库的邮件。旧邮件可从「附件与原件」下载 MIME 后在本地查看，同一标识的自建邮箱投递重试只做去重。
- 附件可用性由 `availability` 表示，分别为已保存、外部引用、缺失或超限。源提供链接时保留该链接。邮件内容或附件读取失败时记录 `content_complete=false` 和脱敏错误。来源已删除标记 `remote_missing`，已存正文及附件继续可查。
- Hub 已读、标签、归档和跨模块关联写入 `local`。初次导入继承来源已读，后续同步保留 Hub 整理。用户点击标记按钮时，网页单独提交 Hub 的已读修改。打开正文和筛选邮件均不改变已读状态。选择条件即时应用，关键词和精确标签通过查找或回车应用。正文 GET、HTML 预览、原件和附件下载仅用于读取。页内可切换纯文本与 HTML，并可下载 MIME、原 HTML 和已取得附件。

### 邮箱导航、未读与归档

顶部选择器和侧边栏共用一个邮箱范围。选择器按地址或名称查找邮箱，切换时保留当前常用视图。从来源文件夹切换邮箱时回到收件箱。点击列表中的邮箱名称直接查看该邮箱收件箱。箭头单独展开或收起分组、外部邮箱和子目录，状态在当前邮件页保留。自建邮箱只显示名称，投递仍使用 `INBOX`。

| 常用视图 | 当前邮箱或全部邮箱中的范围 | 右侧数字 |
|---|---|---|
| 收件箱 | 自建收件和外部来源收件箱，排除 Hub 已归档邮件 | 其中未读数 |
| 未读邮件 | 所有未读邮件，含 Hub 已归档邮件和非收件箱邮件 | 未读总数 |
| 已归档 | Hub 本地已归档邮件 | 其中未读数 |
| 全部邮件 | 所有未移入 Hub 回收站的邮件 | 不单列 |
| 回收站 | 仅 Hub 本地回收站 | 邮件总数 |

前四项均排除 Hub 回收站。邮箱、来源分组和选择器显示完整同步快照中未移入 Hub 回收站的未读总数，包含已归档未读邮件。每封邮件在所属邮箱只计一次，在每个实际来源文件夹各计一次。翻页、关键词和临时筛选不改变这些数字。来源文件夹显示真实归属，包含仍在该来源中的 Hub 已归档邮件。Gmail 系统标签按 ID 显示，嵌套标签只在同步到父标签时分层。来源垃圾箱和来源归档独立于 Hub 的回收站与归档。

阅读区和多选工具栏可以直接归档或取消归档，无须确认。混合选择时只更改需要切换的邮件。操作只改变 `local.archived`，取消归档不会把来源中的已发送邮件或其他文件夹邮件移进收件箱。「整理」保留标签和关联编辑。视图已经限定的归档或已读条件在筛选器中锁定，清除筛选保留当前视图和邮箱范围。

升级后刷新网页，并为每个已有 Outlook 账户主动执行一次「同步原邮箱」。旧快照没有系统目录标识，补齐前可通过全部邮件或实际来源文件夹查看。Graph 同步使用[系统文件夹别名](https://learn.microsoft.com/en-us/graph/api/resources/mailfolder?view=graph-rest-1.0)只读查询尚未识别的 ID，将匹配的 `well_known_name` 作为可选字段随文件夹快照保存。以后复用仍存在的映射，不按显示名称猜测。网页统计不触发外部请求。

### 本地删除和回收站

阅读页可以删除单封邮件。列表点「多选」可逐封勾选或全选已加载的邮件，继续加载不会自动选中新行。切换范围或重新查询会清除选择。普通删除只设置服务端时间 `trashed_at`（Unix 秒）。Hub 回收站独立于 Gmail 的 TRASH 和 Outlook 的已删除邮件文件夹，普通列表、搜索、引用选择和未读数均排除回收站邮件。

在「Hub 回收站」可查看正文、预览、下载附件或原件。恢复会移除删除时间，保留账户、来源文件夹和全部本地整理。彻底删除、清空回收站、删除邮箱均须确认。清空覆盖当前邮箱的整个回收站，选「全部邮箱」时跨邮箱清空，不受分页或关键词筛选限制。服务启动时和运行期间每小时清理已满 30 天的邮件，停机期间到期的在下次启动补清。

外部邮箱操作只影响本地副本。来源邮件以连接 ID 和来源 ID 派生稳定对象 ID，写入正文前检查其回收站状态或永久删除标记。增量、全量和在途读取都不能覆盖回收站副本或重建已删邮件。恢复后才继续接收来源更新。断开连接和重新授权语义不变。

自建邮箱的「设置」可关闭或重新启用收信。删除邮箱直接清除该账户、路由、文件夹及包括归档和回收站在内的全部邮件。旧版已移除地址的历史账户和旧 hosted 账户在「邮箱设置 → 自建邮箱」下可逐个确认清理。同地址新账户使用独立 ID。详见[自建邮箱](selfhost-mail.md)。

### HTTP 与 MCP

一次性 OAuth 回调校验绑定的授权状态。Worker 经独立 Bearer 验证。其余邮件数据 API 校验会话、世代及协议。浏览器写请求还校验 CSRF。请求键在同一世代的回执命名空间内幂等，按对象版本执行更新。

| 功能 | 路由 |
|---|---|
| 配置与邮箱 | `GET /mail/config`，`GET/POST /mail/accounts`，`GET/PUT /mail/accounts/{id}` |
| 授权 | `POST /mail/accounts/{id}/oauth/start`，`GET /mail/oauth/callback` |
| 自建邮箱 | `POST /mail/commands` 使用 create_mailbox（address、label）、update_account。disconnect_account 仅用于外部连接。Worker 专用 `POST /mail/inbound/cloudflare` |
| 本地回收站 | `GET /mail/messages?trash=true`，读取回收站单项与正文也须显式传 `trash=true`。写入使用 `POST /mail/trash` |
| 阅读 | `GET /mail/folders`、`/mail/messages`、`/mail/messages/{id}/content`、`/mail/blobs/{hash}`。消息列表可传 `inbox=true`，在分页前限定普通收件箱，不能与 `folder_id`、`trash=true` 或 `archived=true` 同用 |
| 网页 HTML | `POST /mail/messages/{id}/preview-ticket` 申请单次票据，iframe 通过 `GET /mail/preview` 读取沙箱文档 |
| Hub 整理 | `PUT /mail/messages/{id}/local`，通用 `POST /mail/commands` 也支持 annotate |
| 外部邮箱拉取 | `POST /mail/accounts/{id}/sync` 需要 `request_id` 和 `confirm:true`。原键重试返回原受理结果。`GET /mail/accounts/{id}/sync` 或 `GET /mail/syncs` 读取各账户最近一次状态 |
| 快照 | `GET /mail/objects/{id}`，读取当前账户、文件夹或邮件快照 |

`POST /mail/trash` 传 `request_id` 和 `batch`。单封及批量的 `batch.type` 为 `archive`、`unarchive`、`trash`、`restore`、`purge`，`items` 为按顺序列出的 `[id, base_version]` 数组。范围操作 `empty` 和 `delete_mailbox` 传 `account_id`（仅清空全部时为 null）、已同步的邮件游标 `through` 和邮件数 `messages`，删除邮箱还传账户 `base_version` 与附件数 `attachments`。三个永久操作均要求 `confirm:true`。事务内核对选择、版本和范围，已变化时返回 409 `mail_selection_changed`，刷新核对后使用新请求键。成功回执含请求键、末序号、受影响对象数和时间。MCP 沿用原有工具，不提供删除入口。

邮件查询和本地整理工具见 [MCP](mcp.md#邮件工具)。MCP 拉取 Gmail 和 Outlook会写入 Hub 邮件和游标，须取得用户明确授权。任务中断保留原游标，下一次明确触发可继续读取。网页离线可读取同步摘要、查找已缓存字段和打开缓存且与当前正文散列相符的内容。标签、归档和关联需要联网提交，未提交的编辑只保留在当前页面。附件下载需要联网。

#### 网页 HTML 和纯文本

HTML 在独立文档中显示，禁用脚本、表单与同源权限。网页用现有会话申请 60 秒单次票据，票据绑定世代、邮件版本及外图选项。沙箱端点重新检查登录会话是否有效及邮件版本。六个已登录单页工作台入口文档（`/`、`/materials`、`/finance`、`/calendar`、`/mail`、`/probe`）均通过 `frame-src 'self'` 允许加载同源 iframe 以支持无刷新切换后的邮件 HTML 预览；登录/邀请页与静态脚本样式仍禁止 `frame-src`。

HTML 标签、属性、内联样式和链接协议均按允许列表过滤。默认不发送外部请求。用户可对当前邮件开启 HTTPS 图片，重新打开或切换邮件后恢复默认。CID 仅显示与本封邮件已保存附件的 MIME 类型、大小及内容散列匹配的 PNG、JPEG、GIF 或 WebP，每张上限 768 KiB。HTML 预览正文上限为 4 MiB。

纯文本在离线也可用。带 HTML 的已缓存邮件同时保留可主动打开的正文链接，即使提供方已经返回纯文本。在线取得正文后，本机缓存写入失败仍可阅读。

#### 邮件时间顺序与续页

`/mail/messages` 与 MCP `mail_messages` 默认在完整筛选结果中最新优先。发件地址与所属邮箱地址按 ASCII 忽略大小写相同时，优先 `sent_at`；其余优先 `received_at`。主时间缺失时回退另一时间。两个时间都缺失的邮件排在末尾；同一时点按 Hub ID 的 BINARY 升序确定先后。使用 RFC3339 的真实时点和完整纳秒精度，不用字符串、毫秒或当前页重排代替完整排序，也不改写来源时间字段。

模型没有可靠的原邮箱“已发”方向标志，不能根据可改名的文件夹名推断。当前用所属邮箱地址识别本人发件；来源只给别名而未匹配地址时仍按收件规则。列表标明使用“收件”或“已发”时间，详情同时显示两种时间。邮件和首页共享显示时区，默认香港，可在页面状态面板修改。

邮件 `next_after` 是最长 1024 字符的不透明游标，包含首屏全局序号、完整排序键及绑定查询／世代的摘要。调用方必须原样传回，不能传邮件 ID；改变筛选须去掉 `after`。每页按原时间和 ID 边界继续查询。新邮件和本地标记变更不会作废游标。跨页不保证快照一致，排序或筛选字段改变时可能跳过或再次遇到对象，刷新首屏可查看最新结果。游标序号超过当前水位时返回 HTTP 409 mail_list_changed。

`queries/messages.rs` 在 SQL 完整筛选后流式读取 ID 与排序字段，使用至多 `limit + 1` 个候选的小堆选取页面，再按字节预算加载选中摘要。无需时间索引迁移或新依赖，候选内存随页面上限有界；每次查询仍需检查匹配邮件的时间键，不宣称适合无限规模邮箱。

离线结果在首次查询时从本机快照按同一时间规则排序，并为本次续页保留该结果集合。改变筛选或刷新重新建立集合；离线搜索仅覆盖摘要及版本匹配的已缓存正文。在线续页时断网会从本机副本重新开始并提示，不把服务端游标用于另一份离线副本。迟到结果在会话／查询票据核对后才发布，加载中锁定重复翻页。

### 限额与配置

普通邮件写请求上限 128 KiB。列表目标大小为 1 MiB，调用方根据 `has_more` 和 `next_after` 续读。Worker 入口单独限制为 25 MiB，不可变 BLOB 和外部邮箱 MIME 单个上限为 32 MiB，单附件上限为 10 MiB，每封最多 100 个附件。单封源内容与附件合计上限为 50 MiB。在无法完成一页或一个来源游标的读取时，保留该位置用于复核和重拉。

OAuth 设置见[Gmail 与 Outlook OAuth 只读授权](#gmail-与-outlook-oauth-只读授权)。Gmail 使用 `gmail.readonly`。Outlook 使用委派权限 `offline_access User.Read Mail.Read`。此前已授予更广权限的连接应由所有者在提供方撤销原授权，然后重新连接。新授权会生成适用于当前权限的凭据。真实账号与生产授权由所有者在部署阶段核对。

邮件密钥由服务用户保管，`PERSONAL_HUB_MAIL_KEY_FILE` 指向该用户独占的 32 字节原始密钥。AES-256-GCM 加密凭据，绑定邮箱 ID、提供方与格式。备份原数据库和对应密钥分别保存。

## Gmail 与 Outlook OAuth 只读授权

Google Gmail API v1 与 Microsoft Graph v1.0 邮箱仍由原提供方托管，不依赖 Hub 的 TCP 25。自建域名邮箱部署见[自建邮箱](selfhost-mail.md)。

### 本人配置的最少信息

1. 一个实际可访问的 Hub HTTPS 入口，例如 `https://hub.example.com`。
2. 自己 Google Cloud Web OAuth 应用的 client ID／client secret；自己 Microsoft Entra Web 应用的 client ID／client secret 和账户类型。
3. 在两个应用中登记同一个精确服务器回调：`https://hub.example.com/mail/oauth/callback`。
4. 本人在官方 Google／Microsoft 登录页完成只读授权，再按明确触发同步验证收信与正文。

应用 secret 只写入服务器的受限环境文件，不粘贴聊天，不放入浏览器脚本／Git。已有 `PERSONAL_HUB_MAIL_KEY_FILE` 是独立 32 字节服务器加密密钥，保留原文件及私密备份，不因新增提供方重建。环境文件权限应限制为服务管理员可读；Hub 凭据密钥文件遵循服务用户所有者和 `0600` 检查。

### Gmail 设置

在 Google Cloud 项目启用 Gmail API，设置 OAuth consent screen 的受众、品牌和数据访问；创建 **Web application** 类型的 OAuth client。此实现由 Hub 服务器交换授权码、保存和刷新 token。回调登记为上面的服务器 HTTPS URL。[官方 Web 服务器授权说明](https://developers.google.com/identity/protocols/oauth2/web-server)

申请 `https://www.googleapis.com/auth/gmail.readonly`，用于读取 Gmail 邮件及其实际内容。该权限属于 restricted scope；对外分发和服务器保存受限数据时须按实际用途处理 Google 验证/安全评估要求，本仓库实现不等于应用已获审核。[Gmail 权限定义](https://developers.google.com/workspace/gmail/api/auth/scopes)

External + Testing 只允许已列入的测试用户，最多 100 名；Gmail 权限不属于基础身份例外，测试授权和 refresh token 通常在同意后 7 天过期。长期个人使用也不能假设 token 永久有效；In production 与通过验证是不同状态，未验证警告、用户上限及组织策略仍可能适用。Internal 仅适合所属组织内的账户。[Google 受众、测试与发布状态](https://support.google.com/cloud/answer/15549945)

~~~ini
PERSONAL_HUB_MAIL_GMAIL_CLIENT_ID=replace-with-web-client-id
PERSONAL_HUB_MAIL_GMAIL_CLIENT_SECRET=replace-only-on-server
PERSONAL_HUB_MAIL_GMAIL_REDIRECT_URI=https://hub.example.com/mail/oauth/callback
~~~

生产保持内置 `https://gmail.googleapis.com/gmail/v1`、`https://accounts.google.com`、`https://oauth2.googleapis.com`，不需要设置覆盖变量。开发协议夹具才设置 `PERSONAL_HUB_MAIL_ALLOW_LOOPBACK_HTTP=1` 和三个 `GMAIL_BASE/GMAIL_AUTH_ORIGIN/GMAIL_TOKEN_ORIGIN` 字面回环 HTTP 源，生产不可沿用这些测试地址。

网页 创建 `provider=gmail,config_id=gmail` 的连接，点击授权。Google 同意后回到 Hub 完成一次性 state、PKCE、会话、数据世代与账户版本核对；新 token 不可把既有连接悄悄换成另一邮箱。首次启用后明确同步，查看实际邮箱地址和连接状态。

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

### 授权、断开与重新授权

网页用空对象 {} 调用 POST /mail/accounts/{id}/oauth/start。服务器接收回调，在 /mail 核对授权结果。

授权 state 10 分钟有效、仅一次；会话退出/撤销、世代改变、账户修改和错误提供方均不能复用旧 state。到期前刷新 token，原子更新加密凭据。同步分页、正文或附件读取中途返回 401 时，重新交换 refresh token 后，最多重试对应只读读取一次；刷新失败直接终止该轮，不把失败页当作空结果，也不推进其游标。来源拒绝或撤权后显示需要重新授权，并保留 Hub 已取得的内容和历史记录。

“断开连接”删除该 Hub 连接的凭据并使旧授权状态失效，保留已同步邮件副本、本地整理记录与操作历史。它不宣称替本人撤销 Google／Microsoft 账户里整个应用的外部授权。需要完全撤权时，本人在提供方账户的已连接应用/应用权限页面撤销；随后 Hub 同步会反映失效。重新连接使用同一 Hub 账户和同一原邮箱。此前若已授权写入，先在提供方撤销旧授权，再从 Hub 申请只读权限。

### Gmail 标签、线程和同步

Gmail 邮件 ID 是账户内消息身份，`thread_id` 单独保存；同线程多封邮件不合并成一个对象。源 `labelIds` 映射多项 `folder_ids`，不覆盖 Hub 自己的 `local.tags`。无 TRASH/SPAM 的邮件额外属于 Hub 虚拟 `ALL_MAIL` 视图。

三种来源共用邮件头清洗。每组地址最多保留 100 个有效地址，移除显示名、附件名中的控制字符，按 UTF-8 字节边界截断。外部邮箱对单封过大或损坏的邮件按来源规则处理。自建邮箱解析不完整时保留 MIME 并标记不完整，无法提交时由 R2 保留原件。

Gmail 首次列出所有消息（含垃圾邮件与垃圾箱），完整跟随 page token；记录全量遍历前的 history baseline 并补齐期间变化。后续跟随 history 分页并按最新消息读取应用标签和正文；history 404 触发完整重新对账。单封可重试拉取失败时记录首错并继续拉取其余邮件，只有整轮全部成功才推进 `history_id` 游标（本轮存在失败时保留原游标，已落盘邮件保留并于下次幂等去重）；遇到授权失效等致命错误立即中止。缺失 ID 再次读取确认 404 才标记来源缺失，不删除已保存正文和本地整理记录。[Gmail 同步合同](https://developers.google.com/workspace/gmail/api/guides/sync)

同步保留最多 100,000 个身份／2,000 页／128 MiB 元数据一轮，MIME 逐封处理；超限明确失败且不推进完成游标。单封原始 MIME 32 MiB、单附件 10 MiB、最多 100 个附件及原件+附件等 50 MiB 上限仍适用。保存 Gmail `format=raw` 的实际 MIME 字节和其他响应元数据；不将 MIME 的 base64 字符串再次存进 raw JSON。MIME 解码使用 `mail-parser`，中文头部、地址组、实际附件和必要回复头保留；源未给出的 Bcc 不推测补造。

Graph 递归读取文件夹并使用逐文件夹 delta。失效 delta 会重新对账，邮件使用 immutable ID 追踪。增量列表中的邮件在读取详情时若已不存在，仅将已有本地邮件标为远端缺失，不创建占位。附件列表只取基础字段，引用型附件缺少来源链接时单独读取该附件元数据，保留通过校验的 `sourceUrl`。单封可重试拉取失败时记录不完整状态与首错并继续拉取同文件夹其余邮件及后续文件夹；某文件夹无失败邮件时处理完该文件夹即立即落盘其 `delta_link` 游标，含失败邮件的文件夹不推进游标，整轮结束若存在失败则返回首错标记为 `failed`；致命错误（如授权失效、本地操作失败或 delta 过期）立即中止。`$value` 的 MIME 表示由 Graph 生成。[Graph delta](https://learn.microsoft.com/en-us/graph/api/message-delta?view=graph-rest-1.0)、[immutable ID](https://learn.microsoft.com/en-us/graph/outlook-immutable-id)

### OAuth 验证边界

源码测试与受控 OAuth/REST 服务使用合成地址、独立数据库和实际 MIME/附件。配置模板和隔离协议测试不能证明真实 Google/微软应用已获授权、真实同步已成功或生产已经部署。真实本人登录与生产授信仍是部署上线阶段的输入；真实授权前不读取现有邮箱。

## 数据与恢复

主库保存邮箱账户、文件夹、消息和附件。主库支持从 schema 30 顺序迁移至 34，支持恢复 30–34 备份。私人凭据、外部邮箱收信游标与业务效果回执需要随备份校验。外部邮件文件夹（含 Drafts）属于邮箱数据。

### 收信与本地状态

每次显式收信由账户和请求键绑定，账号至多有一个运行中的拉取。同键重试核对原受理请求。进程中断后，持久状态标记为中断，仍可查看历史结果。获得明确授权后可沿最后完成的游标重新拉取。Graph 按已完成文件夹即时持久化 `delta_link` 游标，Gmail 在整轮无失败时才推进游标／完成清理；单封非致命错误不会丢失已成功落盘的邮件或已完成文件夹的游标，已经写入的内容按来源身份幂等去重。普通基线读取和 ACK 无需触发收信。

新邮件首次入库继承源已读值到 `local.read`；后续拉取只更新来源字段，保留 Hub 已读、标签、归档和关联。网页只在手动切换时单独写入已读状态。正文 GET、下载和 HTML 预览均为读取。自建邮箱新邮件默认未读。

## 存储和搜索

永久删除在同一事务内写入新版本的空墓碑，清除目标所有旧版本及回执中的业务内容，保留序号、版本和幂等键。原单对象回执已清除时重试返回 `receipt_expired`。被删对象的历史变化只返回相应版本的墓碑。搜索视图随对象更新，弱引用不级联删除其他对象。按保留版本的引用回收正文、来源 JSON、MIME 和附件。其他邮件仍以被删原件为来源的附件会先转为独立字节保存。网页同步到墓碑后清理对应正文缓存，离线客户端须重新同步。已有备份和用户下载的文件不变。空间回收见[运行指南](operations.md#历史裁剪)。

版本 31 保留 MIME 原件、规范化正文与来源元数据。新收取的 Graph 元数据移除已保存的 body.content。能从 MIME 精确还原的附件按原件哈希及位置读取，下载时校验内容哈希，无法匹配的附件独立存储。旧版已存原件不改写。搜索通过视图按需读取正文和当前标签，减少持久副本，全文查询会增加读取和 JSON 解析开销。已读和标签更新只写元数据、变化和回执。
