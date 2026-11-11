# Gmail／Outlook 授权与来源合同

本阶段接入 Google Gmail API v1 与 Microsoft Graph v1.0。两类邮箱仍由原提供方托管，不依赖 Hub 的 TCP 25。自建域名邮箱部署另见本阶段自建邮箱说明；cloud-mail 旧适配器不充当自建服务。

## 本人配置的最少信息

1. 一个实际可访问的 Hub HTTPS 入口，例如 `https://hub.example.com`。
2. 自己 Google Cloud Web OAuth 应用的 client ID／client secret；自己 Microsoft Entra Web 应用的 client ID／client secret 和账户类型。
3. 在两个应用中登记同一个精确服务器回调：`https://hub.example.com/mail/oauth/callback`。
4. 本人在官方 Google／Microsoft 登录页完成授权；真实测试发信前另指定自己控制的测试收件地址。

应用 secret 只写入服务器的受限环境文件，不粘贴聊天，不放 Android APK／浏览器脚本／Git。已有 `PERSONAL_HUB_MAIL_KEY_FILE` 是独立 32 字节服务器加密密钥，保留原文件及私密备份，不因新增提供方重建。环境文件权限应限制为服务管理员可读；Hub 凭据密钥文件遵循 [邮件合同](mail.md) 的所有者和 0600 检查。

## Gmail 设置

在 Google Cloud 项目启用 Gmail API，设置 OAuth consent screen 的受众、品牌和数据访问；创建 **Web application** 类型的 OAuth client。此实现由 Hub 服务器交换授权码、保存和刷新 token，Android 只打开系统浏览器，因此这里不是把 client secret 嵌入 Android 的原生 OAuth client。回调登记为上面的服务器 HTTPS URL。[官方 Web 服务器授权说明](https://developers.google.com/identity/protocols/oauth2/web-server)

仅申请 `https://www.googleapis.com/auth/gmail.modify`，覆盖读取、草稿、发送及标签/垃圾箱操作；不申请可绕过垃圾箱永久删除的 `https://mail.google.com/`，也不申请联系人、设置或整个账户权限。该权限属于 restricted scope；对外分发和服务器保存受限数据时须按实际用途处理 Google 验证/安全评估要求，本仓库实现不等于应用已获审核。[Gmail 权限定义](https://developers.google.com/workspace/gmail/api/auth/scopes)

External + Testing 只允许已列入的测试用户，最多 100 名；Gmail 权限不属于基础身份例外，测试授权和 refresh token 通常在同意后 7 天过期。长期个人使用也不能假设 token 永久有效；In production 与通过验证是不同状态，未验证警告、用户上限及组织策略仍可能适用。Internal 仅适合所属组织内的账户。[Google 受众、测试与发布状态](https://support.google.com/cloud/answer/15549945)

```ini
PERSONAL_HUB_MAIL_GMAIL_CLIENT_ID=replace-with-web-client-id
PERSONAL_HUB_MAIL_GMAIL_CLIENT_SECRET=replace-only-on-server
PERSONAL_HUB_MAIL_GMAIL_REDIRECT_URI=https://hub.example.com/mail/oauth/callback
```

生产保持内置 `https://gmail.googleapis.com/gmail/v1`、`https://accounts.google.com`、`https://oauth2.googleapis.com`，不需要设置覆盖变量。开发协议夹具才设置 `PERSONAL_HUB_MAIL_ALLOW_LOOPBACK_HTTP=1` 和三个 `GMAIL_BASE/GMAIL_AUTH_ORIGIN/GMAIL_TOKEN_ORIGIN` 字面回环 HTTP 源，生产不可沿用这些测试地址。

网页或 App 创建 `provider=gmail,config_id=gmail` 的连接，点击授权。Google 同意后回到 Hub 完成一次性 state、PKCE、会话、安装身份、同步世代与账户版本核对；新 token 不可把既有连接悄悄换成另一邮箱。首次启用后明确同步，查看实际邮箱地址和连接状态。

## Outlook 设置

在 Microsoft Entra 注册应用，平台选 **Web** 并登记精确 HTTPS 回调。单个个人 Outlook/Hotmail 邮箱可使用支持个人 Microsoft 账户的应用；组织邮箱还须符合组织 consent 策略。服务器 tenant 可为 `consumers`（个人账户）、`organizations`（组织）或 `common`（应用登记允许的两者），不能用不匹配的账户类型排除本人登录。

使用 delegated `offline_access User.Read Mail.ReadWrite Mail.Send`：读取身份、访问正文附件、保存草稿和整理、明确发送。不是 application permissions，也不使用管理员账户密码、ROPC 或传统密码登录。[Microsoft 授权码与 PKCE](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow)

```ini
PERSONAL_HUB_MAIL_GRAPH_CLIENT_ID=replace-with-entra-client-id
PERSONAL_HUB_MAIL_GRAPH_CLIENT_SECRET=replace-only-on-server
PERSONAL_HUB_MAIL_GRAPH_TENANT=consumers
PERSONAL_HUB_MAIL_GRAPH_REDIRECT_URI=https://hub.example.com/mail/oauth/callback
```

保留正式 Graph 和 Microsoft 登录源的默认值。client secret 到期需在 Entra 建立新 secret 后更新服务器受限配置；不要为便利把 secret 写入连接 URL。创建 `provider=graph,config_id=graph` 连接后完成官方授权，明确信任的组织可能要求管理员同意。

## Android 往返、断开与重新授权

App 用自己的 Bearer 会话发起 `POST /mail/accounts/{id}/oauth/start`，正文 `{"return_to":"android_mail"}`；网页正文保持 `{}`。固定服务器回调完成交换后返回 `dev.personalhub.mail://oauth/complete?authorization=complete|failed`。此 URL 只含结果提示，不传会话、授权码、state、邮箱 token 或秘密。App 回到前台后从正式账户接口重读状态，不能仅信任 URI 中的成功字样。浏览器若未自动唤回，可手动返回 App 再核对。

授权 state 10 分钟有效、仅一次；会话退出/撤销、世代改变、账户修改和错误提供方均不能复用旧 state。模块初始基线未完成前禁止授权。到期前刷新 token，原子更新加密凭据。同步分页、正文或附件读取中途返回 401 时，重新交换 refresh token 后，最多重试对应只读读取一次；刷新失败直接终止该轮，不把失败页当作空结果，也不推进其游标。远端写操作和发送不会因此自动重试。来源拒绝/撤权后显示需要重新授权，不清空本地草稿和未知发送请求。

“断开连接”删除该 Hub 连接的凭据并使旧授权状态失效，保留邮件副本、草稿和操作历史。它不宣称替本人撤销 Google／Microsoft 账户里整个应用的外部授权。需要完全撤权时，本人在提供方账户的已连接应用/应用权限页面撤销；随后 Hub 同步会反映失效。重新连接使用同一 Hub 账户和同一原邮箱，不新建安装身份或重放 unknown 发送。

## Gmail 标签、线程和同步

Gmail 邮件 ID 是账户内消息身份，`thread_id` 单独保存；同线程多封邮件不合并成一个对象。源 `labelIds` 映射多项 `folder_ids`，不覆盖 Hub 自己的 `local.tags`。无 TRASH/SPAM 的邮件额外属于 Hub 虚拟 `ALL_MAIL` 视图。

| 明确动作 | Gmail 远端动作 |
|---|---|
| 已读／未读 | 删除／添加 UNREAD 标签 |
| 归档／选择 ALL_MAIL | 只移除 INBOX，保留其他标签 |
| 添加用户标签 | 添加所选 Label_*，保留其他标签 |
| 移到收件箱 | 如在垃圾箱先 untrash，再加 INBOX、移除 SPAM |
| 移到垃圾邮件 | 加 SPAM、移除 INBOX |
| 删除／垃圾箱 | Gmail trash；不永久删除，不伪造 remote_missing |

其他系统标签不作为“移动”目标。Hub 本地归档是独立整理，不构成远端成功。这里不提供标签创建/重命名/删除或整线程批量修改。

首次列出所有消息（含垃圾邮件与垃圾箱），完整跟随 page token；记录全量遍历前的 history baseline 并补齐期间变化。后续跟随 history 分页并按最新消息读取应用标签和正文；history 404 触发完整重新对账。只有整轮成功才推进 cursor；缺失 ID 再次读取确认 404 才标记来源缺失，不删除已保存正文和本地草稿。[Gmail 同步合同](https://developers.google.com/workspace/gmail/api/guides/sync)

同步保留最多 100,000 个身份／2,000 页／128 MiB 元数据一轮，MIME 逐封处理；超限明确失败且不推进完成游标。单封原始 MIME 32 MiB、单附件 10 MiB、最多 100 个附件及原件+附件等 50 MiB 上限仍适用。保存 Gmail `format=raw` 的实际 MIME 字节和其他响应元数据；不将 MIME 的 base64 字符串再次存进 raw JSON。MIME 解码使用 mail-parser，中文头部、地址组、实际附件和必要回复头保留；源未给出的 Bcc 不推测补造。

Gmail 远端 draft ID 稳定，但修改草稿会更换内部 message ID；发送后 draft 消失，返回新的 SENT message ID。Hub 单独保留 draft link 和发送回执的真实 message ID，不能把旧 draft ID当作已发送消息查证。[Gmail 草稿生命周期](https://developers.google.com/workspace/gmail/api/guides/drafts)

回复/回复全部生成 RFC In-Reply-To 和 References；主题仍属于原讨论时同时带原 threadId。编辑主题开启新讨论时不强制套用旧 threadId。转发使用用户核对的正文和附件建立新消息。[Gmail 线程要求](https://developers.google.com/workspace/gmail/api/guides/threads)

Graph 继续递归读取完整文件夹、逐文件夹 delta，失效 delta 重新对账；移动后仍用 immutable ID 追踪原消息。发送接受与确认已发副本分开，绝不据主题猜测送达。[Graph delta](https://learn.microsoft.com/en-us/graph/api/message-delta?view=graph-rest-1.0)、[immutable ID](https://learn.microsoft.com/en-us/graph/outlook-immutable-id)

## 验证边界

源码测试与受控 OAuth/REST 服务使用合成地址、独立数据库和实际 MIME/附件；测试目标与证据由本阶段交付报告记录。这里的配置模板和协议测试不能证明真实 Google/微软应用已获授权、真实收发已成功或生产已经部署。真实本人登录与明确测试地址仍是后续输入；真实授权前不读取现有邮箱，不发测试信。