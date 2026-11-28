# 邮件合同

## 当前范围

服务端与网页从 Gmail、Outlook Graph 与自建 Mox 收信。当前为 schema 24、全量同步协议 16、模块协议 3、冲突 API 1 与备份格式 1。新库、新世代及旧备份的处理方式见[邮件数据切换](mail-schema-24-cutover.md)。历史网页与邮件交付分别存放在[网页产品记录](history/30-web-product-progress.md)及[邮件阶段记录](history/35-mail-next-stage.md)。

## 来源与保存内容

- 每个 Hub 连接绑定一个原邮箱。邮件身份是 Hub 连接 ID 与来源邮件 ID 的组合。Internet Message-ID 供关联使用。重新授权时核对原邮箱身份。
- Gmail 保存 `format=raw` 的 MIME 字节及实际取得的附件。多标签映射到多个文件夹，单独保存线程 ID。
- Outlook 保存邮件 JSON、正文、Graph `$value` 返回的 MIME 表示，以及 file/item 附件可取得的字节。Graph MIME 表示的 SMTP 原件字节无从保证。
- Mox 保存 IMAP 取得的 MIME 和附件，按文件夹、UIDVALIDITY 和 UID 标识来源。自管部署与开户见[自建邮箱](selfhost-mail.md)。
- 附件可用性由 `availability` 表示，分别为已保存、外部引用、缺失或超限。源提供链接时保留该链接。邮件内容或附件读取失败时记录 `content_complete=false` 和脱敏错误。来源已删除标记 `remote_missing`，已存正文及附件继续可查。
- Hub 已读、标签、归档和跨模块关联写入 `local`。初次导入继承来源已读，后续同步保留 Hub 整理。打开正文或点击已读按钮时，网页单独提交 Hub 的已读修改。正文 GET、HTML 预览、原件和附件下载仅用于读取。页内可切换纯文本与 HTML，并可下载 MIME、原 HTML 和已取得附件。

## HTTP 与 MCP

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

### 网页 HTML 和纯文本

HTML 在独立文档中显示，禁用脚本、表单与同源权限。网页用现有会话及客户端证明申请 60 秒单次票据，票据绑定世代、邮件版本及外图选项。沙箱端点重新检查登录会话、客户端撤销和邮件版本。只有邮件主页面允许加载同源 iframe。

HTML 标签、属性、内联样式和链接协议均按允许列表过滤。默认不发送外部请求。用户可对当前邮件开启 HTTPS 图片，重新打开或切换邮件后恢复默认。CID 仅显示与本封邮件已保存附件的 MIME 类型、大小及内容散列匹配的 PNG、JPEG、GIF 或 WebP，每张上限 768 KiB。HTML 预览正文上限为 4 MiB。

纯文本在离线也可用。带 HTML 的已缓存邮件同时保留可主动打开的正文链接，即使提供方已经返回纯文本。在线取得正文后，本机缓存写入失败仍可阅读。

### 邮件时间顺序与续页

`/mail/messages` 与 MCP `mail_messages` 默认在完整筛选结果中最新优先。发件地址与所属邮箱地址按 ASCII 忽略大小写相同时，优先 `sent_at`；其余优先 `received_at`。主时间缺失时回退另一时间。两个时间都缺失的邮件排在末尾；同一时点按 Hub ID 的 BINARY 升序确定先后。使用 RFC3339 的真实时点和完整纳秒精度，不用字符串、毫秒或当前页重排代替完整排序，也不改写来源时间字段。

模型没有可靠的原邮箱“已发”方向标志，不能根据可改名的文件夹名推断。当前用所属邮箱地址识别本人发件；来源只给别名而未匹配地址时仍按收件规则。列表标明使用“收件”或“已发”时间，详情同时显示两种时间。邮件和首页共享显示时区，默认香港，可在页面状态面板修改。

邮件 `next_after` 现在是最长 1024 字符的不透明游标，包含首屏全局序号、完整排序键及绑定查询／世代的摘要。调用方必须原样传回，不能再传邮件 ID；改变筛选须去掉 `after`。每页在自己的读取事务内核对首屏水位后的变化；如果任何邮件消息或邮箱账户发生变化，返回 HTTP 409 `mail_list_changed`，不混合不同版本的页面。网页保留已有列表并明确提示点击“查找”或“刷新”从最新邮件重新开始；MCP 调用方同样丢弃旧分页、从首屏重读。仅新增同步任务或修改其他模块不会使邮件游标失效。新邮件无论源时间更早还是更晚，都按这一规则处理；没有后台自动翻页或自动写入。

`queries/messages.rs` 在 SQL 完整筛选后流式读取 ID 与排序字段，使用至多 `limit + 1` 个候选的小堆选取页面，再按字节预算加载选中摘要。无需时间索引迁移或新依赖，候选内存随页面上限有界；每次查询仍需检查匹配邮件的时间键，不宣称适合无限规模邮箱。

离线结果在首次查询时从本机快照按同一时间规则排序，并为本次续页保留该结果集合。改变筛选或刷新重新建立集合；离线搜索仅覆盖摘要及版本匹配的已缓存正文。在线续页时断网会从本机副本重新开始并提示，不把服务端游标用于另一份离线副本。迟到结果在会话／查询票据核对后才发布，加载中锁定重复翻页。

2026-11-11 定向验收：2 项查询单元通过（偏移与纳秒、同时间／缺时间、收发回退、全查询分页、游标范围／变化拒绝、转义字节预算与超大单项）；1 项真实 HTTP＋官方 MCP SDK 场景通过，30 封模拟邮件分 25＋5 读取、两层结果一致、标签筛选、草稿不使游标失效、新增邮件使旧游标明确失效且重读首项更新，发送次数为 0。约 219 ms 是本机 debug 测试中包括协议往返及修改的整个短场景耗时，不是生产服务器查询延迟或容量保证。正式提供方旧回归与整体验收由本轮交付记录另外记录。

## 限额与配置

普通邮件写请求上限 128 KiB。列表目标大小为 1 MiB，调用方根据 `has_more` 和 `next_after` 续读。不可变 BLOB 与入站 MIME 的单个上限为 32 MiB，单附件上限为 10 MiB，每封最多 100 个附件。单封源内容与附件合计上限为 50 MiB。在无法完成一页或一个来源游标的读取时，保留该位置用于复核和重拉。

OAuth 设置见 [Gmail／Outlook 授权](mail-oauth.md)。Gmail 使用 `gmail.readonly`。Outlook 使用委派权限 `offline_access User.Read Mail.Read`。此前已授予更广权限的连接应由所有者在提供方撤销原授权，然后重新连接。新授权会生成适用于当前权限的凭据。真实账号与生产授权由所有者在部署阶段核对。

邮件密钥由服务用户保管，`PERSONAL_HUB_MAIL_KEY_FILE` 指向该用户独占的 32 字节原始密钥。AES-256-GCM 加密凭据，绑定邮箱 ID、提供方与格式。备份原数据库和对应密钥分别保存。往期授权、草稿与投递验证记录见[邮件阶段记录](history/35-mail-next-stage.md)。
