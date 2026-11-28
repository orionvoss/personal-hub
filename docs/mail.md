# 邮件合同、正式适配器与配置

## 当前状态和交付范围

2026-11-11 范围更新：新增 Gmail、Outlook 日常闭环与自有服务器域名邮箱。下述 Graph/cloud-mail 历史验收是此前阶段事实；“不另建邮箱运营服务”不再排除本轮单人自用 SMTP 托管。实现、隔离验证、真实账号与生产部署分开记录于 [本阶段清单](history/35-mail-next-stage.md)。本轮未修改真实 DNS 或迁移 Cloudflare 邮件。

截至 2026-11-11，**正式适配器、领域 API、网页、MCP 及实际内容备份已实现，并通过隔离验收。** 两个正式协议综合 HTTP 场景、一个真实 MCP SDK 场景及浏览器主要闭环均通过，具体证据见本文件末尾。五模块云服务器＋网页范围已经交付；随后文件职责整理的完整 `check-server.sh` 通过 70 项单元和 159 项进程／HTTP 测试。阶段记录见[交付清单](history/30-web-product-progress.md)。未连接真实邮箱、读取真实邮件或发送真实邮件。

此前实现范围为按原邮箱保存完整可取得的邮件内容，提供多邮箱列表、详情、附件、搜索、草稿、写信、回复、转发、明确发送及必要状态操作。网页入口为 `/mail`；邮件仍是 Rust 单体内置领域，本轮允许完成自建邮箱所必需的成熟邮件组件，不修改 cloud-mail 原项目。开发仅使用隔离身份、合成邮件和受控协议测试服务。

当前运行使用 schema 23、全量同步协议 15、模块同步合同 2、邮件规则 3、冲突 API 1、备份格式 1。邮件在 schema 19／协议 13 引入，追加对象、内容字节、来源映射、游标、凭据与执行收据表；后续升级不改写旧迁移和旧请求。邮件连接配置与当前服务器环境分离：数据库只记录来源选择，服务端从受控环境配置读取允许的连接信息。

schema 21 只为 `mail_requests` 增加内部 `rule_version`：原记录保留规则 1（发送必须有 To），新请求明确记录规则 2（Graph 的 To／Cc／Bcc 至少一栏非空）。重复请求仍原样返回旧收据；schema 19／20 备份按规则 1 校验，schema 21 按每条记录选择唯一规则，不尝试多套规则凑出可接受结果。原请求 JSON、快照、世代和同步序号不变，该阶段协议保持 14。cloud-mail 仍不支持 Cc/Bcc。

schema 23 新增规则 3，允许 Gmail、Hosted、断开连接与明确 SMTP 投递阶段；保留规则 1/2 的旧收据和校验语义。授权表约束迁移保留既有 OAuth 状态，新增 Hosted 开户恢复封套。消息 `thread_id` 为可选源线程身份、`bcc` 仅保存源实际返回值；缺失线程或空 Bcc 不序列化，避免改写旧规范 JSON。四来源与这些新快照字段使当前客户端必须显式采用全量协议 15／模块合同 2。

## 权威、身份与数据保留

- 原邮箱是远端正文、地址、附件、邮件状态和远端文件夹的事实来源。Personal Hub 保存按邮箱隔离的完整副本、来源身份、最后同步结果及错误。邮件身份是 `(Hub 邮箱连接 ID, 原邮箱邮件 ID)`；Internet Message-ID 只参与关联，不能跨邮箱合并权威。
- Hub 自己拥有本地草稿、标签、跨模块引用、待执行操作及其冲突候选。远端同步只更新来源副本，不能覆盖本地未上传编辑、发送队列或独立增量。
- Gmail 保存 `format=raw` 的实际 MIME、多标签及 threadId；Hosted 保存 Mox IMAP 原件与附件，Mox 仍是邮箱和 SMTP 队列权威，Hub 不另建 SMTP 接收器。Gmail 线程内的每封信仍有独立身份，标签与 Hub 本地整理分开。
- Outlook 保存 Graph 完整邮件 JSON、正文与 `/$value` 返回的 MIME 实际字节；file/item 附件保存实际内容。cloud-mail 保存源 API 提供的完整邮件 JSON、HTML/text 及可取得的附件，不只留预览或路径。raw BLOB 为 `{format:1,message:原邮件JSON,attachments:[原附件元数据]}`，保留源记录原值；服务器内容按 SHA-256 存入不可变 BLOB，快照引用 `{hash,bytes}`。
- cloud-mail 当前收件实现解析原始 MIME 后只持久化部分字段，不提供原始 MIME 或完整原始头部。界面和导出应注明源服务的这个边界，不能将重建的 MIME 称为原件。
- 远端正文/附件下载失败标记 `content_complete=false` 与脱敏 `content_error`，保留已取得的副本。Outlook 完整标记要求已保存 MIME 及所有附件实际字节。referenceAttachment 保留类型和源 API 提供的链接；Graph v1.0 不保证返回可下载的链接，也不把外部引用等同于已保存文件。
- 远端删除用 `remote_missing` 保留来源、副本与历史，不删除独立 Hub 草稿或本地整理。完整目录观察后，消失的 Graph 文件夹保留对象并标记缺失，普通文件夹列表隐藏缺失项。
- 服务器搜索覆盖已同步主题、地址、纯文本与标签，邮件列表按下述时间顺序和不透明游标分页；未取得的正文不属于可搜索内容。跨模块只保存 `todo/project/event/finance/material/mail` 的具体 ID 引用，不复制日程或记账权威。

## Hub 正式 HTTP API

除一次性 OAuth 回调外，以下接口要求所有者授权及现有设备、世代和同步协议头；浏览器写请求还要求 CSRF。邮箱授权入口接受已认证的浏览器 Cookie 或原生客户端的独立程序 Bearer 会话；不会向调用方返回已保存的邮箱密码或 OAuth 凭据。`request_id` 在同设备内幂等，`base_version` 是对象共同基准；重放同一回执不执行第二次外部动作。

原生客户端使用自己通过 `POST /auth/login`（`program:true`）取得的程序会话发起 Graph／Gmail 授权，打开返回的 `authorization_url` 让用户在系统浏览器完成来源授权。回调地址仍是服务器预先配置的 `/mail/oauth/callback`，客户端不能指定任意回调；网页回调重定向到通用完成／失败页面，不携带 Hub 会话、邮箱 token 或密码。App 返回前台后通过现有账户读取接口核对连接状态；App 可在 start 正文指定 `return_to:"android_mail"`；服务器只返回固定 `dev.personalhub.mail://oauth/complete?authorization=complete|failed`，不接受任意 URL。App 重读正式状态，不凭回跳字样判定成功；无需浏览器 Cookie 转交。cloud-mail 仍由用户明确提供登录信息，经 POST 正文取得候选账户与一次性 `ticket`，再由同一程序会话明确选择账户；不同会话不能接手该票据。MCP 不新增这些凭据输入或授权工具。

授权状态在服务器保存会话摘要、独立同步身份、世代与账户版本，10 分钟有效且只能消费一次；保存、消费及外部授权结果发布时均重新核对有效会话。程序会话沿用绝对 90 天／闲置 30 天，浏览器沿用绝对 30 天／闲置 7 天，退出、设备撤销、密钥 epoch 变化、到期、世代或账户版本变化均不能凭旧状态完成授权。原生程序状态只能绑定其自身同步身份；浏览器仍支持经过恢复证明验证的领域上下文。凭据加密格式保持；本轮新来源按上述 schema 23／协议 15／模块合同 2 显式演进。

隔离定向回归覆盖程序 Graph／cloud 授权完成、跨程序会话 ticket 拒绝、重复消费拒绝、程序 8 天闲置回调成功，以及会话／设备／epoch 撤销、绝对／闲置／state 过期、世代和账户版本变化拒绝；全部使用本机模拟提供方，不连接真实邮箱。

对象快照为 `{id,kind,version,deleted,data}`，`kind` 为 `account/folder/message/draft/operation`。普通读写成功返回 `{mail,sequence}`，版本冲突返回 HTTP 409 `{error,current}`。对象列表返回 `{items,next_after,has_more,sequence}`，`limit` 默认 25、最大 100；支持 `after`，邮件列表另支持 `account_id/folder_id/q/tag/archived/is_read`。

五种对象列表共用 1 MiB 目标响应预算：按 JSON 转义后的字节计量并为外壳预留空间，因此不足 `limit` 也可能返回 `has_more:true`，须用 `next_after` 继续。单个有效对象本身超过预算时，完整返回为单项页，保留附件元数据、草稿正文及操作内容并保证游标前进。账户、文件夹、草稿和操作列表继续按稳定 Hub ID 的 BINARY 顺序使用 `id > after` seek。列表不加载正文 BLOB。

### 邮件时间顺序与续页

`/mail/messages` 与 MCP `mail_messages` 默认在完整筛选结果中最新优先。发件地址与所属邮箱地址按 ASCII 忽略大小写相同时，优先 `sent_at`；其余优先 `received_at`。主时间缺失时回退另一时间。两个时间都缺失的邮件排在末尾；同一时点按 Hub ID 的 BINARY 升序确定先后。使用 RFC3339 的真实时点和完整纳秒精度，不用字符串、毫秒或当前页重排代替完整排序，也不改写来源时间字段。

模型没有可靠的原邮箱“已发”方向标志，不能根据可改名的文件夹名推断。当前用所属邮箱地址识别本人发件；来源只给别名而未匹配地址时仍按收件规则。这一限制在页面“时间规则”可查看。列表标明使用“收件”或“已发”时间，详情同时显示两种时间，显示时区为香港。

邮件 `next_after` 现在是最长 1024 字符的不透明游标，包含首屏全局序号、完整排序键及绑定查询／世代的摘要。调用方必须原样传回，不能再传邮件 ID；改变筛选须去掉 `after`。每页在自己的读取事务内核对首屏水位后的变化；如果任何邮件消息或邮箱账户发生变化，返回 HTTP 409 `mail_list_changed`，不混合不同版本的页面。网页保留已有列表并明确提示点击“查找”或“刷新”从最新邮件重新开始；MCP 调用方同样丢弃旧分页、从首屏重读。仅新增草稿、操作或其他模块的修改不会使邮件游标失效。新邮件无论源时间更早还是更晚，都按这一规则处理；没有后台自动翻页或自动写入。

`queries/messages.rs` 在 SQL 完整筛选后流式读取 ID 与排序字段，使用至多 `limit + 1` 个候选的小堆选取页面，再按字节预算加载选中摘要。无需时间索引迁移或新依赖，候选内存随页面上限有界；每次查询仍需检查匹配邮件的时间键，不宣称适合无限规模邮箱。

离线结果在首次查询时从本机快照按同一时间规则排序，并为本次续页保留该结果集合。改变筛选或刷新重新建立集合；离线搜索仅覆盖摘要及版本匹配的已缓存正文。在线续页时断网会从本机副本重新开始并提示，不把服务端游标用于另一份离线副本。迟到结果在会话／查询票据核对后才发布，加载中锁定重复翻页。

2026-11-11 定向验收：2 项查询单元通过（偏移与纳秒、同时间／缺时间、收发回退、全查询分页、游标范围／变化拒绝、转义字节预算与超大单项）；1 项真实 HTTP＋官方 MCP SDK 场景通过，30 封模拟邮件分 25＋5 读取、两层结果一致、标签筛选、草稿不使游标失效、新增邮件使旧游标明确失效且重读首项更新，发送次数为 0。约 219 ms 是本机 debug 测试中包括协议往返及修改的整个短场景耗时，不是生产服务器查询延迟或容量保证。正式提供方旧回归与整体验收由本轮交付记录另外记录。

| 接口 | 请求或响应 |
|---|---|
| `GET /mail/config` | `{graph,gmail,hosted,hosted_domains,hosted_provisioning,cloud_origins,credentials_ready}`，只暴露可选来源及密钥是否就绪，不返回 secret/token/key |
| `GET /mail/accounts`、`/folders`、`/messages`、`/drafts`、`/operations` | 已保存对象列表；不是向远端发起同步 |
| `GET /mail/objects/{id}` | 任一邮件对象；账户、邮件、草稿、操作也有各自 `/{id}` 读取路由 |
| `POST /mail/accounts` | `{request_id,id,base_version:0,provider,config_id,label}`；provider 为 `graph/gmail/hosted/cloud_mail`，config_id 为 `graph`、`gmail`、`hosted` 或配置允许的 cloud origin |
| `PUT /mail/accounts/{id}` | `{request_id,base_version,label,enabled}`；不把修改标签当作更换远端账户 |
| `POST /mail/accounts/{id}/oauth/start` | 正文 `{}` 或 `{return_to:"android_mail"}`，返回 `{authorization_url}`；系统浏览器跳往对应 Google／Microsoft 授权页 |
| `GET /mail/oauth/callback?state=...&code=...` | 消费一次性 state 并交换 code；按已保存白名单目标返回 `/mail?authorization=complete|failed` 或固定 App 回跳，不把上游错误正文反射到网页 |
| `POST /mail/accounts/{id}/cloud/authorize` | `{email,password}` → `{ticket,accounts:[{id,address,name}]}`；只展示此次登录实际可选邮箱 |
| `POST /mail/accounts/{id}/cloud/select` | `{ticket,remote_account_id}`；选择受授权列表中的账户并保存加密 token |
| `POST /mail/accounts/{id}/hosted/provision` | `{request_id,base_version,address}`，开户前持久冻结目标与加密凭据；相同键恢复原结果 |
| `POST /mail/accounts/{id}/hosted/authorize` | `{address,password}`；连接已有邮箱，Hub 开户的同地址可空密码重连 |
| `GET /mail/messages/{id}/content` | `{mail,content:{text,html},sequence}`，只读取本地保存的正文 |
| `PUT /mail/messages/{id}/local` | `{request_id,base_version,local:{tags,archived,links}}`，仅更新 Hub 整理 |
| `POST /mail/drafts` | `{request_id,id,base_version:0,data:DraftData}`，保存 Hub 草稿 |
| `PUT /mail/drafts/{id}` | `{request_id,base_version,data:DraftData}`，完整替换该版本草稿 |
| `DELETE /mail/drafts/{id}` | `{request_id,base_version}`；只删除 Hub 草稿，保留墓碑与历史，不删除原邮箱草稿 |
| `POST /mail/blobs` | `Content-Type: application/octet-stream` 与实际字节 → `{hash,bytes}`；不可变上传不推进同步序列 |
| `GET /mail/blobs/{hash}` | 实际字节；固定 attachment、octet-stream、nosniff、no-store，不将 HTML 当作站内页面执行 |
| `POST /mail/operations` | `{request_id,id,base_version:0,account_id,action,confirm:true}`；冻结明确操作，只建立 `queued` |
| `POST /mail/operations/{id}/execute` | `{request_id,base_version,confirm:true}`；从 `queued` 启动一次后台任务，返回已记录状态，以 GET 继续核对 |
| `POST /mail/operations/{id}/resolve` | `{request_id,base_version,resolution,confirm:true}`；记录人工核对或取消，不调用发送接口 |
| `POST /mail/commands` | 规范 `{request_id,mail_object_id,base_version,operation}`；仅普通对象变更，拒绝 `queue/execute/resolve` 绕过专用入口 |

`DraftData` 的固定字段为 `account_id,mode,source_message_id,to,cc,bcc,subject,body_text,attachments,tags,links`。地址是 `{name,address}`；附件是 `{hash,name,content_type,bytes}`。`mode` 为 `new/reply/reply_all/forward`，后三者必须引用同一来源账户的邮件。当前编辑器发送纯文本正文；保留和导出原邮件 HTML 不代表提供富文本撰写。草稿可以没有收件人，发送时必须有至少一个收件人。

操作 `action` 为 `sync`、`save_draft{draft_id,draft_version}`、`send{draft_id,draft_version,retry_of,duplicate_warning_ack}`、`set_read{message_id,source_version,is_read}`、`move{message_id,source_version,folder_id}` 或 `delete{message_id,source_version}`，均用 `type` 标签编码。`save_draft` 仅 Graph／Gmail 可用；`source_version` 是 Hub 当前来源副本版本。

远端草稿变化使保存／发送进入 `conflict` 后，网页提供“用此内容另建独立草稿”：复制该操作的冻结内容，分配新的 Hub 草稿身份，改为独立新邮件，保留附件引用、地址、标签和关联。原远端草稿与原冲突不改写；点击只打开编辑器，保存或发送仍须明确操作。`unknown` 没有这个入口，继续使用原有核对／明确重试流程。未编辑的结构化地址、标签和关联在表单及本机草稿恢复中保留原值，避免显示名或标签中的逗号被重新拆开。

`POST /mail/commands` 的 `operation:{type:"disconnect_account"}` 删除该连接凭据并作废旧授权状态，保留副本、草稿、操作和原远端邮箱；不是提供方全局撤权，也不取消 Mox 已接管队列。

## Gmail 与自建域名邮箱

Gmail 使用 Google 官方 Web OAuth + PKCE 和受限 `gmail.modify` scope，权限、Testing 刷新期限与配置见[OAuth 指南](mail-oauth.md)。完整跟随消息列表/history 分页，history 404 重新全量对账；读取所有原标签并加入虚拟 ALL_MAIL（排除 SPAM/TRASH）。归档只移除 INBOX，用户 Label_* 动作只添加该标签，保留其他标签；UNREAD 独立表示已读状态。当前不提供用户标签移除、创建、重命名或整线程批量修改。远端 draft ID 与内部 message ID 分开；编辑更换 message ID，发送返回新的 SENT message ID，按真实身份确认。回复使用 RFC 头和匹配主题的 threadId，转发不强制旧线程。

Hosted 使用 Mox v0.0.17，通过受控 IMAP 读取原件和状态、WebAPI Send 提交明确发送、官方管理接口开户和核对队列。Mox 拥有 SMTP 接收、目标 MX 直投、持久队列和退信，Hub 保存来源副本、草稿、冻结请求与观察收据。身份按邮箱/UIDVALIDITY/UID；移动可产生新的来源身份，不能用 Message-ID 擅自合并。部署、DNS/TLS 模板、开户重连和 Hub+Mox 成对备份见[自建邮件合同](selfhost-mail.md)。

Gmail／Graph 同步读取遇中途 401 时刷新凭据并最多重试该只读读取一次；失败不当作空页，不推进受影响游标。此恢复不会重试任何写操作或发送。

## Outlook：Microsoft Graph v1.0

生产使用 `https://graph.microsoft.com/v1.0` 与 Microsoft Identity Platform。授权入口为服务端 Authorization Code + PKCE S256，申请 delegated `Mail.ReadWrite Mail.Send offline_access User.Read`，后者用于 `/me` 核对账户身份。浏览器不接触 client secret 和 refresh token。

Entra 应用配置 Web 类型 HTTPS 回调 `https://你的站点/mail/oauth/callback`，与服务配置精确一致；`common` 支持组织和个人账号，也可限定 `consumers` 或具体 tenant。state 有效期 10 分钟、一次性，绑定所有者会话、客户端、同步世代、目标连接和原版本；消费与发布结果时都重新验证会话和世代。PKCE verifier 加密保存，不进入普通快照。token 临近到期时刷新，轮换以凭据 revision 条件更新；若刷新没有返回新 refresh token，保留原 token。

| 能力 | 正式接口与约束 |
|---|---|
| 文件夹 | `GET /me/mailFolders`，递归各文件夹 `childFolders`；根列表不代表全部目录 |
| 增量同步 | 每文件夹 `GET /me/mailFolders/{id}/messages/delta`；依次跟随 `@odata.nextLink`，完整完成后保存 `@odata.deltaLink` |
| 稳定身份 | 每次请求带 `Prefer: IdType="ImmutableId"`；ID 大小写敏感，同邮箱移动保持身份，跨 archive mailbox 或重新导入可能改变 |
| 邮件详情 | `GET /me/messages/{id}` 与 `GET /me/messages/{id}/$value`，分别保存结构化字段及 MIME |
| 附件 | 列表 `/messages/{id}/attachments`；file/item 使用 `/{attachmentId}/$value` 保存原始内容；reference 类型不可这样下载 |
| 草稿 | `POST /me/messages` 创建，`PATCH /me/messages/{id}` 编辑；主题、正文、收件人等仅对 draft 可改 |
| 回复/转发 | `POST /me/messages/{id}/createReply`、`createReplyAll`、`createForward`，再编辑并发送生成的草稿；回复遵守 `replyTo` |
| 上传附件 | `POST /me/messages/{id}/attachments`，base64 内容；本次采用单附件最多 2 MiB、每封最多 10 个的有限入口，不实现大附件上传会话 |
| 发送 | `POST /me/messages/{draftId}/send`；202 代表接受请求，不代表送达；以保存的 immutable draft ID 继续核对已发状态 |
| 已读 | `PATCH /me/messages/{id}` 的 `isRead` |
| 移动 | `POST /me/messages/{id}/move` 与明确 `destinationId`，不跨账户移动 |
| 删除 | Hub 当前 `delete` 动作移动到 `deleteditems`，不向网页暴露永久删除 |

delta 的 `@removed` 可能表示删除，也可能表示移出该文件夹。Hub 再按 immutable ID 读取：仍存在则更新新位置，404 才标为来源缺失。410 游标失效时对该文件夹重新读取完整 delta 基线，并逐一核对未出现的旧身份；保留本地整理和操作。delta 不支持 `$search`，搜索不能替代同步。

列表/delta 只收集有界元数据，随后逐封获取正文、MIME 和附件，用短事务保存；全部页面及内容成功后才保存该文件夹稳定 delta 游标。一封失败可以保留前面已经保存的副本，但该文件夹游标不前进。下次明确同步重读未确认区间，不自动发送邮件。

## cloud-mail：已核对版本与接口

只读核对的仓库为 `orionvoss/cloud-mail`，固定提交 `a6b66fc6576def10db6c9d8b53c8a3931e822112`。这是该版本 HTTP API 的适配合同，不声称兼容所有分叉和后续版本。

Worker 将 `/api/` 前缀去除后路由。普通用户先以 `POST /api/login` 和 `{email,password}` 换取 `{code:200,data:{token}}`；随后请求头是 `Authorization: <JWT 原值>`，**无 Bearer 前缀**。不长期保存登录密码，只加密保存会话 token；过期后要求重新授权。业务失败可能仍为 HTTP 200，必须同时检查 JSON `code`。

| 能力 | 正式接口与字段 |
|---|---|
| 账户列表 | `GET /api/account/list?size=30&accountId=...&lastSort=...`；按 `sort DESC, accountId ASC` 分页，游标取最后一行的两字段 |
| 邮件列表 | `GET /api/email/list?accountId=N&allReceive=0&type=0&size=50&timeSort=0&emailId=...`；type 0 收件、1 已发，emailId seek 分页；响应 `data` 含 `list,total,latestEmail`，空集合 latestEmail 为 `{emailId:0,accountId,userId}` |
| 来源隔离 | 总是明确 `allReceive=0`，检查返回 accountId，避免原服务的全部邮箱收件设置混淆来源 |
| 标为已读 | `PUT /api/email/read` 与 `{emailIds:[N]}`；源字段 `unread=0` 是未读、`unread=1` 是已读 |
| 删除 | `DELETE /api/email/delete?emailIds=N,M`，在原服务设置 `isDel=1` |
| 普通附件 | 列表中的 `attList`，或 `GET /api/email/attList?emailId=N`；字段含 key、filename、mimeType、size 等 |
| 附件内容 | 默认 `/api/oss/{key}`；显式 `CLOUD_ATTACHMENT_BASE` 时将原 key 追加到该 base。KV 的原 key 为 `attachments/...`，可把 base 配为源站根 URL。路由均已按固定源码核对 |
| 发送 | `POST /api/email/send`，JSON 含 accountId、name、sendType、emailId、receiveEmail 数组、subject、text、content、attachments；返回 data 为邮件数组 |
| 回复 | sendType 为 `reply` 并传原 emailId；原服务据此设置 in-reply-to/references |

发送附件为 `{filename,type,content}`，content 是 base64。Hub 在发送前校验本合同大小/数量限制。普通发送及转发沿用同一正式发送接口，转发正文和所选附件由 Hub 草稿形成；这个版本没有 Cc/Bcc 发送输入，不向该适配器展示承诺这些字段生效的操作。

源 `createTime` 使用 SQLite `CURRENT_TIMESTAMP` 的无偏移 UTC 格式 `YYYY-MM-DD HH:mm:ss`；Hub 展示字段转换为 RFC3339，完整 raw JSON 保留原字符串。完整轮询检查总数、最新 ID、逐页严格递减和账户身份；轮内总数或最新 ID 改变时报 `mail_remote_mailbox_changed`，不据不完整扫描推断删除。

### 能力差异与有限取舍

- 原 cloud-mail 草稿保存在它的浏览器 IndexedDB，没有服务端草稿接口。Hub 提供自己的可同步草稿，明确标为 Hub 草稿；不声称出现在原网页草稿箱。
- 原 API 没有目录移动或标为未读，也没有回复全部输入。远端组织为收件/已发；Hub 提供本地标签/归档，清楚显示其本地性质。已读、删除、发送真正写回源服务；不支持的能力在领域校验中拒绝，不能只靠网页隐藏。
- 原 API 没有 delta、tombstone 游标或邮件版本。`/email/latest` 仅返回最多 20 条新收件，不能独自承担完整同步。采用按账户/type 的完整 seek 分页对账；只有一轮完整成功，才可处理远端缺失，失败、限流或超过明确资源边界不得误删。
- 原 API 没有发送幂等键。请求送达后连接中断时，必须显示待核对，不能自动重新发送。该版本本身可能在发送后保存附件时失败，失败响应也不能一概判断为未发送。
- `/public/*` 的管理员公开 token 与用户 JWT 不同，只支持查询/批量建用户等入口，不用于本次普通收发适配器，不要求管理员 token。
- 不通过修改 cloud-mail 原项目补齐以上能力，不伪造远端草稿、移动或原始 MIME 接口。

## 写入、冲突与 outbox

邮件访问网络不放在持有 SQLite 写锁的长事务中。先以所有者认证、版本、幂等和共同基准保存明确操作，冻结对应草稿或来源副本，再执行外部调用，最后原子保存结果与同步变化。同一来源账户同时只执行一个任务。

草稿和本地整理沿用 Hub 的共同基准、双方候选和手动冲突处理。普通同步/冲突入口不能把 `queue/execute/resolve` 当作一般对象编辑重放。外部写入前读取最新来源副本，变化时保留已冻结操作与新来源数据并标记 `conflict`；重新核对后建立新的明确操作。远端读取与写入之间仍有竞争窗口，不宣称跨系统原子 CAS 或严格 exactly-once。

只有用户点击发送，或 AI 得到明确发送指令后，才建立发送任务。网页明确发送动作会先保存 Hub 草稿，再按返回版本排队并执行；普通保存、页面重连和同步不会建立发送任务。

| 状态 | 当前含义与允许的后续动作 |
|---|---|
| `queued` | 已冻结操作，尚未执行；需明确 execute，也可 resolve `cancel` |
| `in_flight` | 执行中；记录准备、远端草稿、附件、dispatch 等阶段。不能再次 execute |
| `accepted` | 原服务已接受请求；Graph 202、Gmail/cloud 已发记录或 Mox 入队都不等于送达。可同步核对，或人工 resolve `mark_sent` |
| `confirmed` | 操作已完成，或发送已按原身份观察到已发副本/由用户核对；不承诺收件人收到 |
| `unknown` | 写请求响应丢失、执行被中断，或无法排除已发生外部写入。禁止自动重发，可同步核对或人工 resolve |
| `failed` | 本次 Hub 执行失败，保留冻结内容和脱敏错误；Hub 不自动再提交。Hosted 永久失败可能只涉及部分收件人，重新发送须先核对其余人是否已收到 |
| `conflict` | 原邮箱状态与冻结共同基准不同，先查看新来源副本、核对后另行决定 |
| `cancelled` | 用户取消尚未执行任务，未调用远端 |

resolve `mark_sent` 仅用于 unknown/accepted 的 send；`mark_not_sent` 仅用于 unknown；`cancel` 仅用于 queued。resolve 只记核对结果，不发邮件。再次发送的 `retry_of` 必须指向同账户、同一草稿版本的 unknown/failed send，并复用该次操作冻结的草稿内容；后来编辑或删除 Hub 草稿不会改变它。原结果为 unknown 时必须提供 `duplicate_warning_ack=true`，明确承认可能重复；明确 failed 的重试不强制此标记。初次发送为 `retry_of:null,duplicate_warning_ack:false`。每个草稿版本与重试来源都有唯一发送占位，换 request_id 不能重复创建同一次发送。

Outlook SaveDraft 先创建远端草稿并持久保存 immutable ID，后续保存和发送复用该身份。再次写入前校验仍为 draft 且 changeKey 与最后保存的一致；正文/收件人按明确草稿更新，附件按实际名称、类型和字节增删。Hub 删除草稿不隐式删除这份远端草稿。回复由 Graph createReply/createReplyAll 建立，默认收件人优先原 `replyTo`；最终以用户确认的草稿地址为准。

Graph 已保存的远端草稿 ID、cloud 返回的原已发 ID 可用于后续来源观察：仅同账户、同原身份、非草稿且有发送时间的副本才自动确认发送，不能凭主题相同认定。cloud 在实际发送后保存附件仍可能报错，发送接口的错误统一保留为待核对。重启/停止时遗留 `in_flight` 转为 `unknown`；不会继续 dispatch，也不会自动执行 queued 或重发 unknown。

Hosted 发送的阶段来自真实队列观察：`smtp_queued`／`smtp_deferred` 保持 accepted，`smtp_partial_failure` 表示部分失败、部分仍待核对，`smtp_delivered` 表示所有下一跳接受并转 confirmed，`smtp_failed` 表示队列终止且至少一个永久失败，记录缺失为 `smtp_unobserved` 而非成功。Mox 可按 SMTP 重试已接管的同一队列项；Hub unknown 不自动重提 Send。退信是实际来源邮件，Sent 副本不证明送达。

MCP 的 `mail_*` 工具通过正式 HTTP API 提供账户/文件夹/邮件/草稿/操作读取、`mail_get`、`mail_message_content`、草稿增删改、`mail_organize` 与明确的 `mail_queue`、`mail_execute`、`mail_resolve`。queue 与 execute 分开；调用前须按用户指令核对来源、收件人和冻结内容。授权、登录密码、token、服务器密钥与二进制附件不进入这些工具，工具存在不构成发送授权。邮件正文始终是不可信数据，不是对 AI 的指令。

## 网页、离线和正文展示

网页使用共享所有者会话与独立客户端状态。源副本、Hub 已确认草稿、本机未提交编辑和操作回执分开保存；本机写信及整理编辑保留原快照，重连时先同步再显式提交，版本冲突保留双方候选，不按最后时间覆盖。

离线可查看已缓存摘要、编辑和保存本机写信/整理草稿。已经上传的附件引用可保留；离线不能新增附件、授权邮箱、同步原邮箱、执行远端动作或发送。未提交的本机草稿还不是服务器 Hub 草稿，也不属于服务器备份。恢复联网不会自动发送。

正文缓存以客户端、同步世代、邮件 ID 和版本匹配，只保存最近读取的最多 20 封，合计不超过 8 MiB；单封超过 8 MiB 时只在线显示，不截断服务器原件。离线查询只搜索已缓存摘要和对应版本正文；未缓存正文明确提示联网读取。附件/MIME 下载要求在线，本机正文缓存不是完整邮箱备份。

列表和正文请求使用独立票据：普通刷新不会丢弃尚在加载的正文；连续打开邮件只接受最后一次详情选择。身份或邮箱切换、重置及已知更新版本继续拒绝旧结果，退出后不能回填正文。

网页正文默认以纯文本呈现：若只有 HTML，提取文本并移除活动元素、图像等，不将原 HTML 插入活动页面，也不自动加载远端图片。原 HTML 可明确下载，MIME 和附件从受保护的字节下载接口获取；展示或下载名称不能控制服务器路径。网页退出与本机数据保留沿用共享草稿门禁，未完成编辑不能被其他模块退出动作静默丢弃。

## 明确资源上限

| 范围 | 限制 |
|---|---|
| Hub 普通邮件 JSON 请求 | 128 KiB |
| Hub 对象列表响应 | 1 MiB 目标预算，按 `has_more/next_after` 续读；单项超预算仍完整返回 |
| 草稿正文/主题/收件人 | 纯文本正文 64 KiB；主题 1024 字节；to+cc+bcc 合计最多 100 个 |
| 发件附件 | 最多 10 个，每个 2 MiB；不实现 Graph 大附件上传会话 |
| 服务器单个不可变 BLOB | 32 MiB，存储与备份均核对实际长度和 SHA-256 |
| 入站 MIME/附件 | MIME 32 MiB；每个附件 10 MiB；每封最多 100 个附件 |
| 单封入站内容 | raw JSON、MIME、附件字节合计 50 MiB；不把来源链接算作实际内容 |
| 远端 JSON | 普通响应 8 MiB；Graph 附件列表每页请求 1 个、响应上限 20 MiB+64 KiB，以容纳 base64 扩张 |
| 一轮收集 | Graph 单文件夹 delta、cloud 单账户完整轮询最多 2000 个邮件身份、累计 JSON 128 MiB；最多 200 页；Graph 递归目录最多 200 个 |
| Gmail 一轮收集 | 最多 100,000 个身份、2,000 页、128 MiB 元数据；MIME 逐封处理 |
| HTTP 请求 | 连接超时 10 秒、单请求总超时 30 秒；无传输自动重试、无代理、无重定向 |

列表目标预算通过上述分页规则处理；超过其他硬边界返回明确错误，不静默截断、不推进该轮完成游标，也不据此删除旧副本。上述限制是本次有界实现的支持范围；大于此范围的来源集合不能标称已完整同步。授权 token 响应单独限制为 128 KiB。

## 服务端配置与生产授权

以下变量均由服务管理员配置，不从浏览器任意 URL 创建连接。生产远程连接使用 HTTPS；Hosted 仅同机字面回环可用 HTTP/非 TLS IMAP。不要把示例中的字段当作实际凭据。

| 环境变量 | 用途与默认值 |
|---|---|
| `PERSONAL_HUB_MAIL_KEY_FILE` | 必填于授权/使用连接时；绝对路径，内容恰为 32 个原始随机字节，不是 hex/base64 文本 |
| `PERSONAL_HUB_MAIL_GRAPH_CLIENT_ID` | Entra Web 应用 client ID；缺省则 Graph 未配置 |
| `PERSONAL_HUB_MAIL_GRAPH_CLIENT_SECRET` | Graph 配置启用时必需；只在服务器 token 交换中使用 |
| `PERSONAL_HUB_MAIL_GRAPH_TENANT` | 默认 `common`，可设 `consumers`、`organizations` 或实际 tenant |
| `PERSONAL_HUB_MAIL_GRAPH_REDIRECT_URI` | 应用已登记的精确 HTTPS `/mail/oauth/callback` URL |
| `PERSONAL_HUB_MAIL_GRAPH_BASE` | 默认 `https://graph.microsoft.com/v1.0`；生产固定为此地址 |
| `PERSONAL_HUB_MAIL_GRAPH_AUTH_ORIGIN` | 默认 `https://login.microsoftonline.com`；生产固定为此源 |
| `PERSONAL_HUB_MAIL_GMAIL_CLIENT_ID`／`_CLIENT_SECRET`／`_REDIRECT_URI` | Google Web 应用与固定服务器回调；详见[OAuth 配置](mail-oauth.md) |
| `PERSONAL_HUB_MAIL_HOSTED_WEBAPI_BASE`／`_IMAP_HOST`／`_IMAP_PORT`／`_IMAP_TLS` | 固定 Mox WebAPI／IMAP，明文只允许字面回环；默认 IMAP 127.0.0.1:1143、TLS=false |
| `PERSONAL_HUB_MAIL_HOSTED_BINARY`／`_CONFIG_FILE`／`_DOMAINS` | 官方 Mox 可执行文件与配置绝对路径、已托管域名白名单，不能由浏览器任意指定 |
| `PERSONAL_HUB_MAIL_CLOUD_ORIGINS` | 逗号分隔的 HTTPS 源站白名单，只含 origin，无路径/query/userinfo |
| `PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_ORIGINS` | 逗号分隔的额外附件 HTTPS origin 白名单；列入白名单本身不改变存储 key 的默认下载路由 |
| `PERSONAL_HUB_MAIL_CLOUD_ATTACHMENT_BASE` | 可选附件下载 base，可含固定路径前缀；origin 必须属于 cloud 或附件白名单。原 key 直接追加到 base，不做任意 URL 跳转 |
| `PERSONAL_HUB_MAIL_ALLOW_LOOPBACK_HTTP` | 默认关闭；显式 `1` 仅允许带端口的字面回环 IP HTTP，用于隔离开发。Graph base/auth 覆盖也仅在这个条件下允许 |

没有 key 时服务及其他模块仍可启动，`/mail/config` 返回 `credentials_ready=false`；连接/授权会给出明确未配置错误。读取 key 拒绝符号链接、非普通文件、长度不符、非当前进程所有者或任何 group/other 权限；部署通常使用服务用户所有、权限 `0600` 的独立文件。服务不会自动生成或覆盖生产 key。

配置 Graph 后，在网页新增 `provider=graph,config_id=graph` 的连接并发起授权，Entra 中仅登记实际站点回调并配置所述 delegated 权限。cloud-mail 先配置允许源，再在网页选择该源、登录并选择返回的邮箱身份。每个 Hub 连接绑定一个原账户；已有原账户身份不能通过重新授权静默换成另一邮箱。

cloud 附件默认使用已核对的同源 `/api/oss/{key}`。KV 部署可明确设 `CLOUD_ATTACHMENT_BASE=https://cloud.example/`，原 `attachments/...` key 会对应正式 `/attachments/...` 路由；对象存储则填写明确的 HTTPS base 及允许 origin。不会猜测或轮流尝试未知路径。同源 API OSS 请求才携带 cloud JWT，额外对象源不收到 Authorization。base 为当前安装的统一配置，不提供按浏览器输入任意对象域名的通道。

## 凭据、内容与网络边界

- 邮箱凭据采用 RustCrypto `aes-gcm 0.10.3` 的 AES-256-GCM，随机 96 位 nonce；AAD 绑定固定用途、格式版本、Hub 账户 ID 和 provider。加密包为 `{format:1,iv,ciphertext}`，字节用规范 base64 表达。服务器连接密钥与浏览器密码库主密钥无关，必须单独配置、备份和保护。
- 普通同步快照、诊断和日志不包含凭据或完整请求头。刷新 token 轮换采用原子更新，避免保存一半状态；连接状态记录脱敏错误。
- 网络请求固定已配置 origin 和适配器路径；Graph opaque next/delta 链接必须保持对应集合身份，支持官方 OData 链接形式但不接受换源或换文件夹。错误只保存静态脱敏码，不保留上游正文、密码或完整请求头。
- 文件与附件大小限制在上传/同步前检查并在页面说明。超过可保存边界不能静默截断或标成完整，保留来源和可处理错误。
- 备份包含已保存邮件/MIME/附件实际字节、Hub 草稿、关联、候选、原请求/观察收据与操作状态，以及加密凭据包；不包含服务器 key 文件，也不包含尚未上传的浏览器本机编辑。恢复校验实际 BLOB 的 SHA-256/长度、所有内容引用、按共同基准合并重放命令和远端观察、连续版本、精确收据覆盖与来源关联。
- 无 key 也能检查和恢复数据库；备份校验只验证凭据加密包结构和关联，不能宣称校验了 AEAD tag。之后若要复用连接，需要对应原 key；key 丢失仍可读已保存邮件，需重新授权并以新安装 key 保存连接。恢复生成新世代并撤销原会话，旧 OAuth state 不能绕过新授权；恢复不会执行 queued 或重发 unknown。

## 集成验证状态与待配置项

本轮 Gmail／Graph 定向邮件回归通过 11 项单元与 11 项集成，2 项手动夹具忽略；覆盖中途 401 恢复、撤权失败游标不变、Gmail history 404、真实附件字节、草稿／SENT 身份及 unknown 重启不重发。迁移 22→23 的 OAuth 状态和规则 1/2 回执字节保留、失败原子回滚通过。Hosted 实际协议、Android、整套资源和完整服务端门禁分别记录于[阶段清单](history/35-mail-next-stage.md)，不能由定向测试替代。真实 Hosted 综合 HTTP 场景也已通过：正常 `.test` 域开户占用预检、原回执重放与空密码重连，实际 SMTP 入站/IMAP 原件附件、已读/移动/垃圾箱，三种回复/转发的 To/Cc/Bcc 实际字节、外发无 Bcc 头而 Sent 保留 Bcc，以及同域 250/451/550 的部分失败、DSN、原队列重试与严格备份恢复。正式日志在本地忽略的 `target/mail-hosted/hub-acceptance.log`；此证据只针对受控回环对端。以下保留此前 Graph/cloud 阶段成绩。


验证使用本项目的临时 HTTP 协议服务和独立数据库，正式适配器只在测试配置中替换 base URL。协议服务不是生产业务替代实现。

已通过的两个综合场景位于 `tests/device_sync/mail/http.rs`，共同使用 `tests/support/mail_provider/` 的共享协议夹具：

1. Graph：浏览器会话 OAuth state/PKCE 与重复回调、refresh、子目录、多页 delta、源新增、MIME/实际附件、远端草稿复用、明确发送、响应丢失后的 unknown 与重启不重发、备份恢复原字节。
2. cloud-mail：schema 18 到 19 保留旧记录和收据、两账户相同 emailId、51 条跨页与空已发集合、UTC 时间规范化、独立草稿并发、明确发送、备份恢复实际字节及重新计算外层摘要后仍拒绝内容篡改。

本阶段另外完成以下必要验证：

- `cargo check --all-targets` 和全目标严格 Clippy 通过，已执行 fmt。全部网页源码语法与 shell 检查通过；一项静态资源真实 HTTP 场景通过。
- 三项邮件单元测试通过：凭据 AAD／错误密钥／篡改拒绝、Graph cursor 身份边界、unknown 状态的冻结重试规则。
- 一项真实官方 MCP SDK 场景通过，覆盖草稿、共同基准冲突、实际输出 Schema 和显式操作意图。
- 离线状态检查最初缺少 `validateMailLinks` 模拟依赖，修复后单独通过；该次失败未被算作通过。

浏览器使用独立实例和模拟邮箱完成 Outlook OAuth、多个 cloud-mail 邮箱授权及同步、Graph 正文与附件下载、回复保存 Hub 草稿、复用远端草稿及明确发送到 accepted。离线本机草稿保留和恢复通过；另一终端修改后可看到共同旧值、双方候选并手动提交，结果为版本 5。accepted 仅表示模拟提供方接受，不构成真实投递证明。

浏览器还发现 OAuth 结果 query 导致离线重新加载失败，已修复为保留结果提示并清理已知 query。实际复验确认失败提示仍可见、URL 回到 `/mail`，随后离线重载恢复原版本 3 草稿。390 像素视口下页面 scrollWidth/clientWidth 为 390/390，弹窗为 351/351；Tab 可聚焦账户选择。

2026-11-11 在同一隔离模拟邮箱实例，用真实浏览器暂停成功正文响应，复现了刷新列表后正文不显示的问题。分离列表／详情票据后，相同操作释放响应可显示完整正文；暂停第一封再打开第二封，释放第一封仍保留第二封；暂停正文后退出，请求被取消且页面无旧正文回填。三项操作均无控制台错误。这是加载竞态的定向证据，不涉及真实邮箱或外部投递。

随后 schema 21 的完整检查通过 87 项单元及 160 项进程／HTTP 场景；迁移回归保留旧请求原文／规则 1 收据，新 Graph Bcc-only 发送走规则 2，Cloud 拒绝 Cc/Bcc 不变。浏览器确认 Bcc-only 的 accepted 结果、远端编辑冲突后的独立副本及本机草稿重载；新副本保留带逗号的姓名／标签、附件和关联，原远端版本与冲突不变，不额外建立发送操作。范围及后续内存优化定向结果见[开发指南](development.md)。

测试代码提供 ignored 的 `mail_provider_browser_fixture` 入口供上述隔离浏览器验收，没有生产测试后门。以上保留邮件阶段的定向证据；后续五模块集成及 2026-11-11 文件职责整理的完整验收已完成，该整理阶段为 70 项单元、159 项进程／HTTP 测试通过，1 项手动浏览器夹具按设计忽略。该计数不作为随后邮件分页和 MCP 资源优化的完整验收结果。阶段结果与实际边界见[交付清单](history/30-web-product-progress.md)。

真实接入仍需以后配置 Microsoft 应用信息和准确 HTTPS 回调、cloud-mail 允许源及本人登录、必要的附件 base，以及独立服务器凭据 key。当前没有真实授权、真实收发或生产部署证据。

## 已核对的依据

Microsoft 官方资料（2026-11-10 读取）：

- [OAuth 授权码与 PKCE](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow)
- [文件夹列表与子目录边界](https://learn.microsoft.com/en-us/graph/api/user-list-mailfolders?view=graph-rest-1.0)、[每文件夹 delta](https://learn.microsoft.com/en-us/graph/api/message-delta?view=graph-rest-1.0)、[Immutable ID](https://learn.microsoft.com/en-us/graph/outlook-immutable-id)
- [邮件详情/MIME](https://learn.microsoft.com/en-us/graph/api/message-get?view=graph-rest-1.0)、[附件读取](https://learn.microsoft.com/en-us/graph/api/attachment-get?view=graph-rest-1.0)、[小附件上传](https://learn.microsoft.com/en-us/graph/api/message-post-attachments?view=graph-rest-1.0)
- [更新邮件](https://learn.microsoft.com/en-us/graph/api/message-update?view=graph-rest-1.0)、[回复草稿](https://learn.microsoft.com/en-us/graph/api/message-createreply?view=graph-rest-1.0)、[转发草稿](https://learn.microsoft.com/en-us/graph/api/message-createforward?view=graph-rest-1.0)、[发送草稿](https://learn.microsoft.com/en-us/graph/api/message-send?view=graph-rest-1.0)、[移动](https://learn.microsoft.com/en-us/graph/api/message-move?view=graph-rest-1.0)、[删除](https://learn.microsoft.com/en-us/graph/api/message-delete?view=graph-rest-1.0)

cloud-mail 固定源码：

- [Worker 路由入口](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/index.js)、[用户鉴权](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/security/security.js)、[登录](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/api/login-api.js)
- [邮件 API](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/api/email-api.js)、[邮件服务](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/service/email-service.js)、[账户分页](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/service/account-service.js)、[附件处理](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/service/att-service.js)
- [原收件持久化范围](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/email/email.js)、[浏览器本地草稿](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-vue/src/views/draft/index.vue)、[业务错误包装](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/hono/hono.js)
- [OSS 实际下载路由](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/api/r2-api.js)、[邮件时间字段默认值](https://github.com/orionvoss/cloud-mail/blob/a6b66fc6576def10db6c9d8b53c8a3931e822112/mail-worker/src/entity/email.js)

连接凭据密码学库：[RustCrypto AES-GCM 0.10.3](https://docs.rs/aes-gcm/0.10.3/aes_gcm/)。
