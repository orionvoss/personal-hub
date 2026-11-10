# 邮件合同与适配设计

## 当前状态和交付范围

2026-11-10：**本文件记录待实施的当前设计。** 已只读核对 Microsoft 官方文档及 `orionvoss/cloud-mail` 源码，尚未实现、隔离验证或连接真实邮箱。后续完成实现时应更新本节及实际验证证据，不能把下列设计当成交付证明。

目标是按原邮箱保存完整可取得的邮件内容，提供多邮箱列表、详情、附件、搜索、草稿、写信、回复、转发、明确发送及必要状态操作。邮件继续是 Rust 单体内置领域，不另建邮箱运营服务，不修改 cloud-mail 原项目。开发仅使用模拟身份、邮件和协议测试服务。

两个正式适配器为 Microsoft Graph v1.0 与 cloud-mail 当前用户 HTTP API。不同源服务的能力差异要进入 API 能力响应和网页提示，不提供未接通按钮，不把本地操作标成远端同步成功。

## 权威、身份与数据保留

- 原邮箱是远端正文、地址、附件、邮件状态和远端文件夹的事实来源。Personal Hub 保存按邮箱隔离的完整副本、来源身份、最后同步结果及错误。邮件身份是 `(Hub 邮箱连接 ID, 原邮箱邮件 ID)`；Internet Message-ID 只参与关联，不能跨邮箱合并权威。
- Hub 自己拥有本地草稿、标签、跨模块引用、待执行操作及其冲突候选。远端同步只更新来源副本，不能覆盖本地未上传编辑、发送队列或独立增量。
- Outlook 保存 Graph 属性、正文与 `/$value` 返回的 MIME 实际字节；文件与邮件附件保存实际内容。cloud-mail 保存源 API 提供的全部邮件字段、HTML/text 及可取得的附件，不只留预览或路径。
- cloud-mail 当前收件实现解析原始 MIME 后只持久化部分字段，不提供原始 MIME 或完整原始头部。界面和导出应注明源服务的这个边界，不能将重建的 MIME 称为原件。
- 远端文件/附件下载失败要明确标为内容不完整，允许重试；不能将只有元数据的状态宣称为完整备份。Outlook referenceAttachment 保留外部链接及类型，不把外部链接等同于已保存文件。
- 本地搜索覆盖已同步的主题、地址、文本与标签，查询结果标明来源邮箱。跨模块只保存具体对象引用，不复制日程或记账权威。

## Outlook：Microsoft Graph v1.0

生产使用 `https://graph.microsoft.com/v1.0` 与 Microsoft Identity Platform。授权入口为服务端 Authorization Code + PKCE S256，申请 delegated `Mail.ReadWrite Mail.Send offline_access User.Read`，后者用于 `/me` 核对账户身份。浏览器不接触 client secret 和 refresh token。

Entra 应用配置 Web 类型 HTTPS 回调。回调地址与服务配置精确一致；`common` 支持组织和个人账号，也可限定 `consumers` 或具体 tenant。`state` 必须短期、一次性，绑定发起时的所有者会话与目标连接；错误、撤销和重新授权保持可见。刷新 token 轮换与连接状态一起原子保存。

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
| 删除 | 默认移动到 `deleteditems`；需要永久删除时另行明确动作，调用相应正式删除接口 |

delta 的 `@removed` 可能表示删除，也可能表示移出该文件夹；不能仅凭某文件夹移除事件删除整个邮箱的副本。同步游标失效时重新建立对应远端集合基线，保留本地编辑和操作。delta 不支持 `$search`，搜索不能替代同步。

## cloud-mail：已核对版本与接口

只读核对的仓库为 `orionvoss/cloud-mail`，固定提交 `a6b66fc6576def10db6c9d8b53c8a3931e822112`。这是该版本 HTTP API 的适配合同，不声称兼容所有分叉和后续版本。

Worker 将 `/api/` 前缀去除后路由。普通用户先以 `POST /api/login` 和 `{email,password}` 换取 `{code:200,data:{token}}`；随后请求头是 `Authorization: <JWT 原值>`，**无 Bearer 前缀**。不长期保存登录密码，只加密保存会话 token；过期后要求重新授权。业务失败可能仍为 HTTP 200，必须同时检查 JSON `code`。

| 能力 | 正式接口与字段 |
|---|---|
| 账户列表 | `GET /api/account/list?size=30&accountId=...&lastSort=...`；按 `sort DESC, accountId ASC` 分页，游标取最后一行的两字段 |
| 邮件列表 | `GET /api/email/list?accountId=N&allReceive=0&type=0&size=50&timeSort=0&emailId=...`；type 0 收件、1 已发，emailId seek 分页；响应 `data` 含 `list,total,latestEmail` |
| 来源隔离 | 总是明确 `allReceive=0`，检查返回 accountId，避免原服务的全部邮箱收件设置混淆来源 |
| 标为已读 | `PUT /api/email/read` 与 `{emailIds:[N]}`；源字段 `unread=0` 是未读、`unread=1` 是已读 |
| 删除 | `DELETE /api/email/delete?emailIds=N,M`，在原服务设置 `isDel=1` |
| 普通附件 | 列表中的 `attList`，或 `GET /api/email/attList?emailId=N`；字段含 key、filename、mimeType、size 等 |
| 附件内容 | 配置的对象域名，或 `/api/oss/{key}`；KV 部署还提供 `/attachments/...`。仅从明确允许的源获取，保存实际字节 |
| 发送 | `POST /api/email/send`，JSON 含 accountId、name、sendType、emailId、receiveEmail 数组、subject、text、content、attachments；返回 data 为邮件数组 |
| 回复 | sendType 为 `reply` 并传原 emailId；原服务据此设置 in-reply-to/references |

发送附件为 `{filename,type,content}`，content 是 base64。Hub 在发送前校验本合同大小/数量限制。普通发送及转发沿用同一正式发送接口，转发正文和所选附件由 Hub 草稿形成；这个版本没有 Cc/Bcc 发送输入，不向该适配器展示承诺这些字段生效的操作。

### 能力差异与有限取舍

- 原 cloud-mail 草稿保存在它的浏览器 IndexedDB，没有服务端草稿接口。Hub 提供自己的可同步草稿，明确标为 Hub 草稿；不声称出现在原网页草稿箱。
- 原 API 没有目录移动或标为未读。远端组织为收件/已发；Hub 可提供本地标签/归档，清楚显示其本地性质。已读、删除、发送真正写回源服务。
- 原 API 没有 delta、tombstone 游标或邮件版本。`/email/latest` 仅返回最多 20 条新收件，不能独自承担完整同步。采用按账户/type 的完整 seek 分页对账；只有一轮完整成功，才可处理远端缺失，失败、限流或超过明确资源边界不得误删。
- 原 API 没有发送幂等键。请求送达后连接中断时，必须显示待核对，不能自动重新发送。该版本本身可能在发送后保存附件时失败，失败响应也不能一概判断为未发送。
- `/public/*` 的管理员公开 token 与用户 JWT 不同，只支持查询/批量建用户等入口，不用于本次普通收发适配器，不要求管理员 token。
- 不通过修改 cloud-mail 原项目补齐以上能力，不伪造远端草稿、移动或原始 MIME 接口。

## 写入、冲突与 outbox

邮件访问网络不放在持有 SQLite 写锁的长事务中。先以现有所有者认证、版本、幂等和共同基准规则保存明确操作，再执行外部调用，最后原子保存结果与同步变化。

草稿和本地整理沿用 Hub 的并发候选及手动冲突规则。外部写入执行前读取可比较的最新远端状态；与操作共同基准不符时保留双方候选，等待明确决定。未验证远端服务的条件写支持前，不宣称跨系统原子 CAS 或严格 exactly-once。

只有用户点击发送，或 AI 得到明确发送指令后，才建立发送任务。已授权发送和一般离线草稿保存分开。outbox 状态至少区分待执行、执行中、远端已接受、已核对、可重试失败及结果待核对。恢复、重启和重连不自动重发结果未知的任务。

Outlook 使用远端草稿 immutable ID 协助核对；cloud-mail 使用源账户、已发记录和已保存请求信息供用户核对，不能仅凭主题相同自动认定。请求结果未知时保留内容，提供明确核对/再次发送入口；再次发送必须揭示可能已发送的事实。

适用 MCP 能力包括读取已同步邮件、草稿与本地整理以及明确命令的状态操作/发送。授权回调、登录密码、token 和加密配置密钥不通过普通 MCP 内容输出，不因工具存在而自动授权发送。

## 凭据、内容与网络边界

- 邮箱凭据用成熟 AEAD 库加密持久化。安装时产生独立的服务器连接密钥，权限受限、与数据库备份分开保存；它与浏览器密码库主密钥无关。丢失该密钥后保留邮件内容，但连接需要重新授权。
- 普通同步快照、诊断和日志不包含凭据或完整请求头。刷新 token 轮换采用原子更新，避免保存一半状态；连接状态记录脱敏错误。
- Graph next/delta URL 仅接受已配置 Graph HTTPS origin 和适配器路径；cloud-mail API/附件 origin 明确配置。禁止重定向把 Authorization 传给其他 origin，限制超时、响应大小和下载并发。
- 正文按不可信内容处理：默认安全文本，HTML 使用禁脚本的沙箱与有限内容策略，外部资源默认不自动加载。下载名称不能控制本地路径；附件以下载而非可执行页面响应。
- 文件与附件大小限制在上传/同步前检查并在页面说明。超过可保存边界不能静默截断或标成完整，保留来源和可处理错误。
- 备份恢复包含已保存的邮件和附件实际字节、本地草稿、关联、候选及发送状态。恢复后连接密钥另行配置/重新授权，未知发送保持待核对，不因恢复触发真实发送。

## 隔离验证计划与待配置项

验证使用本项目的临时 HTTP 协议服务和独立数据库，正式适配器只在测试配置中替换 base URL。协议服务不是生产业务替代实现。

必要代表性场景：

1. OAuth state/PKCE、重复回调拒绝、refresh 轮换和授权失败保留草稿。
2. Graph 多页 delta、子目录、移动/删除语义、MIME 与附件字节、草稿→发送接受→已发核对。
3. cloud-mail 两账户相同 emailId、50 条以上分页、HTTP 200/code 401、外部已读/删除对账及附件内容。
4. 发送请求已收到但响应丢失；重启及恢复不重发，人工核对入口可结束未知状态。
5. 离线编辑与远端独立新增同时保留，同草稿并发产生双方候选；备份恢复核对内容哈希。
6. 不可信 HTML、越界 nextLink/附件 URL、过大响应和附件拒绝；浏览器核心读写及键盘/窄屏使用。

以后真实接入需用户配置：Microsoft 应用 client ID、client secret、tenant、精确 HTTPS 回调；cloud-mail HTTPS API 地址、本人登录及选定邮箱，必要时附件 origin；安装端连接凭据加密密钥。正式部署、真实授权和真实发送不属于开发验证，也不是本轮完成条件。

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
