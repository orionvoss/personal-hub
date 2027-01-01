# 自建邮箱的接收、切换和恢复

Cloudflare Email Routing 接收互联网邮件，独立 Email Worker 先把原始 MIME 和信封放进私有 R2，再向 Queues 发送对象 ID。队列消费者经主站 HTTPS 投递。Hub 管理地址、解析和存储邮件，网页与 MCP 使用现有邮件接口。无需在服务器开放邮件端口、安装新进程或为每个地址单独配置路由。不提供发信、转发或外部邮箱登录。

以下操作用于后续部署。先保留原 cloud-mail 的 Worker、路由和数据，现有 MX 已指向 Cloudflare 时沿用。为 Hub 建立全新资源，避免接触原桶、数据库及 KV。

## 1. 先升级 Hub

1. 按[部署指南](deployment.md#升级)验证升级前一致备份，单独安全保管原私有配置、访问密钥、mail.key 和探针备份。使用包含迁移 034 的版本。若旧配置中曾填写 `PERSONAL_HUB_MAIL_HOSTED_*`，先在停机窗口移除这些废弃行，受管安装会拒绝未知配置项。原本没有部署旧邮箱的实例无需额外处理。
2. 按原方式停服、升级、启动。主库 30–33 顺序迁移至 34，保留登录、会话、数据世代、业务记录和邮件历史。旧 `hosted` 邮箱可查看历史或手动彻底清理，升级删除旧开户表、旧邮箱专用凭据和游标，不会把它们激活为收件地址。不要重新初始化 owner 或 mail.key。旧程序不能直接打开已升级的主库。
3. 以服务账号在安装前缀运行 `bin/personal-hubctl inspect`，检查版本和密钥状态。刷新工作台，确认四个模块、探针、已存邮件与现有授权可用。此时可以保持入站关闭。发布包包含指南，Worker 从同一版本的源码目录 `worker/` 单独维护。

## 2. 配置独立凭据和 HTTPS

用密码管理器生成 32 字节安全随机数并编码为 64 位小写十六进制。也可在受控的本机私有终端用 `openssl rand -hex 32`，避免终端录屏、日志和命令历史保存输出。只在安装目录下的 `config/personal-hub.env`（服务账号所有、0600）和 Worker Secret 中使用同一值。不要复用所有者密钥、会话、Agent 令牌、邮件加密密钥或 Cloudflare API 令牌。

~~~ini
PERSONAL_HUB_MAIL_INBOUND_DOMAINS=example.org,example.net
PERSONAL_HUB_MAIL_INBOUND_TOKEN=替换为生成的64位小写十六进制值
~~~

域名使用 ASCII 或已转换的 Punycode，最多 20 个，按完整域名匹配，不包含通配符。两个配置项同时留空或删除时入口返回 404。填写不完整或格式错误时先修正配置。按既有服务管理方式重启 Hub，执行 `bin/personal-hubctl inspect` 确认 `inbound_configured=true`。网页只显示域名和启用状态，无法确认远端路由是否已接通。仅使用自建收件不需要生成 OAuth 加密密钥。

沿用主站可信证书和原 Host。若 Nginx 已透传 POST、Authorization、Content-Type 和 X-Mail-Envelope，请求体上限为 32 MiB，无需调整全站。下例仅用于需要单独匹配路径时，在主站 HTTPS server 内合并并沿用原有安全设置。将上游按现有回环监听替换。仅放行这个路径的机器投递，不放宽其他页面或 Agent 入口。

~~~nginx
location = /mail/inbound/cloudflare {
    client_max_body_size 25m;
    proxy_set_header Host $http_host;
    proxy_set_header X-Forwarded-Proto https;
    proxy_set_header Authorization $http_authorization;
    proxy_pass http://127.0.0.1:3000;
    proxy_next_upstream off;
    proxy_cache off;
    proxy_read_timeout 65s;
    access_log off;
}
~~~

修改后用 `nginx -t` 校验，再按现有流程重载。不要记录请求头、信封、请求体、凭据或附件。避免重定向、交互式挑战和外部登录拦截该精确路径。无认证 POST 应返回 401。Worker 只访问 HTTPS，拒绝跟随重定向。鉴权在读取请求体前完成，凭据仅能提交邮件，不能用于网页登录或读取数据。

## 3. 创建资源并部署 Worker

在可信开发机用 Node.js 24 和仓库锁定的 Wrangler。先在 Cloudflare 账户启用 R2 Standard，确认可用额度、计费和权限。以下名称须在目标账户中独立且未被占用。若冲突，替换命令和 `wrangler.jsonc` 中对应名称。不要对现有生产 Worker 执行这些命令。

~~~sh
cd worker
npm ci
npm run check
npx wrangler login
npx wrangler whoami
npx wrangler r2 bucket create personal-hub-spool
npx wrangler queues create personal-hub-delivery
~~~

使用私有部署副本，将 `wrangler.jsonc` 内的 `HUB_URL` 替换为实际主站完整地址，例如 `https://hub.example.org/mail/inbound/cloudflare`。核对 Worker 名、桶绑定 `SPOOL`、队列生产者 `DELIVERY`、同名队列消费者和每 15 分钟的 Cron。不要公开桶、启用测试域名或为 pending/ 设置自动过期。无须绑定 D1、KV 或发件服务。

~~~sh
npx wrangler deploy
npx wrangler secret put HUB_TOKEN
~~~

第二条按提示输入同一投递令牌，不传命令行参数。先部署到空队列、无路由的新 Worker，设置 Secret 后再接通邮件。检查已部署版本的绑定、队列消费者和 Cron。不要把修改后的真实配置提交到 Git。`npm run check` 只做本地类型检查、模拟测试与打包预演。

轮换时先生成新令牌，短暂停止队列消费或安排低流量窗口，更新 Hub 私有配置并重启，再执行 `npx wrangler secret put HUB_TOKEN`，核对测试邮件后恢复正常消费。切换间隙的 401 会重试。怀疑泄漏时优先撤掉旧令牌，检查失败对象并按下文补投。移除域名会导致该域名新投递被永久拒收，维护时应暂停消费或关闭整个接收入口。

## 4. 单地址灰度与回退

1. 在 Hub 的“邮件 → 邮箱设置 → 添加邮箱”选自建邮箱，填显示名、前缀并选域名。先用一个未被使用的测试地址。前缀为 1–64 个英文字母、数字、点、下划线、加号或连字符，点不能在首尾或连续，地址总长不超过 254。地址整体转 ASCII 小写，停用仍占用地址。Hub 不移除点或加号后缀。若启用 Cloudflare 子地址规则，单独核对实际传到 Worker 的信封地址。
2. 记录原路由动作和目标。在 Cloudflare 的 Compute → Email Service → Email Routing → Routing Rules 中，仅为测试地址创建一条具名规则，动作选 Send to a Worker，指定新 Worker。避免同一地址出现多条规则。具名规则优先于 Catch-all，其他地址继续走原系统。[官方路由规则](https://developers.cloudflare.com/email-service/configuration/email-routing-addresses/)
3. 部署验收时用受控测试邮件验证纯文本、中文、HTML、附件和密送。核对网页刷新、MCP 查询、附件内容、时间、R2 清理及队列积压。设置短暂维护窗口验证临时失败后补投。核对其他地址仍由原系统接收，勿从真实邮箱复制验证码或正文到日志。
4. 确认稳定后先在 Hub 创建全部需要的地址，再考虑将 Catch-all 改指新 Worker。逐项核对已有具名规则，它们仍会优先。无需逐个在 Cloudflare 新建日常地址。切换前未创建的地址会被拒收。
5. 切换异常时立即把 Catch-all 和已改的具名规则恢复到原目标，停用新增测试规则。保留新 Worker、队列和 R2，单独处理切换窗口内已收的邮件。回退路由不会把已入队的邮件转交原系统。历史 cloud-mail 邮件以后按原收件人、来源身份、原件和附件另行导入 Hub，本次没有长期同步连接或迁移操作。

## 5. 确认、重试和临时存储

- Worker 在 email 事件内等待 R2 原件和元数据写入，写入失败向平台抛出异常。[Email handler 文档](https://developers.cloudflare.com/email-service/api/route-emails/email-handler/)说明临时错误返回 SMTP 4xx。发件方是否重试和多久后停止由对方决定。平台收件前、发件方不重试或独立触发多个事件均不在 Hub 去重保证内。
- `pending/<id>` 保存字节，元数据 envelope 为 URI 编码的 JSON，含随机 ID、信封 from/to、UTC 接收毫秒和原始长度。队列仅传 ID。消费者使用 `POST /mail/inbound/cloudflare`、`Authorization: Bearer …`、`X-Mail-Envelope` 与 `Content-Type: message/rfc822`，直接流式传输二进制。Hub 以信封为准，忽略 To 对实际路由的影响。地址必须已创建且处于启用期。显示名变化不改变启用时间，停用、删除会拒收仍在途的邮件，重启用或重建后拒绝早于新启用时间的邮件。两侧应保持时钟准确。停用保留历史，可重新启用。确认删除邮箱直接移除路由、账户及其全部邮件、原件和附件，跳过回收站。旧版本已移除地址的历史邮箱必须由用户在邮箱设置中逐一确认清理，迁移不会自动删除邮件。同地址重新创建使用新账户，旧投递重试按投递身份、信封和 MIME 的摘要核对。
- Hub 用投递 ID 与规范化收件人标识一笔投递。重复请求核对信封和 MIME 哈希，不依赖 Message-ID。文件夹、邮件、原件、附件引用、来源身份、变化及回执一次提交。只有 HTTP 200、ID 一致且 status 为 stored、stored_incomplete 或 duplicate 才按成功清理。解析或附件不完整时仍可从 Hub 下载原件，查看 content_error。密钥错误、超限、标识冲突、响应无法识别及 5xx 等均保留原件。
- 域名不允许、未知、停用、删除或过期收件人返回匹配 ID 的 HTTP 422 rejected。该结果发生在 SMTP 接收之后，不向发件人退信。Hub 不入库，Worker 标记 `rejected/<id>`，至少隔离 24 小时，之后由 Cron 清除原件和标记。不要对这类地址自动补投。
- 每次 HTTPS 尝试超时 60 秒，依次延迟 1、5、20、60、120、240、480 分钟。第八次仍失败写入 `failed/<id>`，停止自动消费该对象，保留 pending 原件。队列还给处理器异常预留重试。队列或 R2 故障时监控 Worker 错误，不能仅看队列深度。
- 入队成功写 `queued/<id>` 提示。Cron 每次分页检查最多 9 个原件，无提示则重投，提示写入中断可能产生重复任务。入队持续失败或有提示但满 24 小时未完成，扫描时转为人工处理。分页位置保存在 scan-cursor。每小时可检查 36 个对象，大量垃圾邮件或积压会推迟发现和清理，切换前要评估实际流量。严禁按年龄批量清空 pending。孤立的空 queued 提示仅在确认同 ID 已无原件后清除。

### 查看失败与人工补投

在 R2 控制台查看 failed/，小文件仅含分类，如 http_401、http_413、transport_or_ack、queue_expired 或 enqueue_expired。确认 pending/ 中同 ID 原件仍在，检查 Hub 状态、Nginx 上限、Worker Secret、队列和 Cron。排除故障后使用 Cloudflare [队列写入 API](https://developers.cloudflare.com/queues/examples/publish-to-a-queue-via-http/)。使用单独的队列写入 API Token，准备账户 ID、队列 ID 和 32 位小写十六进制对象 ID。以下 Bash 在受控管理机执行，关闭命令跟踪。

~~~bash
read -rp 'Account ID: ' account
read -rp 'Queue ID: ' queue
read -rp 'Delivery ID: ' id
read -rsp 'Queue API token: ' api_token
printf '\n'
if [[ $id =~ ^[0-9a-f]{32}$ ]]; then
  printf 'Authorization: Bearer %s\n' "$api_token" |
    curl --fail-with-body --silent --show-error -H @- -H 'Content-Type: application/json' \
      --data "{\"body\":{\"id\":\"$id\",\"manual\":true}}" \
      "https://api.cloudflare.com/client/v4/accounts/$account/queues/$queue/messages"
fi
unset api_token
~~~

核对 API 的 success、队列结果和 Hub 邮件。入队成功不代表已入库。人工任务保留原 ID 并可越过 failed 标记，成功后清除原件和标记。不要通过重新上传原件生成新 ID。若无法解析或长期超限，先在私有环境妥善保存原件与信封，再评估修复或独立导入。不要向外部诊断服务上传邮件。

## 备份和恢复

主库备份包含已提交邮件、MIME、附件、路由启用时间、本地整理和去重身份。格式 1 支持 schema 30–34。R2 是暂存区，不属于 Hub 一致快照。私有配置、原 mail.key、投递令牌按[运维指南](operations.md)分开保管。

恢复前暂停消费或关闭 Hub 入站接口，保留原库和暂存区。先恢复到新目录，核对备份时间点、地址与启用时间、历史邮件及凭据，按恢复流程重新登录。旧快照可能缺少新地址，或重新启用已经删除的地址，须先对照切换记录处理差异。快照前已入库的邮件重试可识别重复。快照之后的原件如果仍在 R2，可在核对路由后继续投递。已经确认并从 R2 清理的邮件无法从队列重建，须依赖更近备份、原库或独立留存。需要时在恢复前单独保全原件和元数据。确认无误后恢复消费，检查 failed/。

## 资源、限制与费用

- [Email Routing 计费](https://developers.cloudflare.com/email-service/platform/pricing/)与[限制](https://developers.cloudflare.com/email-service/platform/limits/)列出免费路由及入站单封 25 MiB 上限，含 MIME 编码和附件。Hub 该入口限制相同，单 BLOB 32 MiB、单附件 10 MiB、最多 100 个附件、源内容及附件合计 50 MiB。超出附件能力时可能仅能取回 MIME 原件。
- [Workers 限制](https://developers.cloudflare.com/workers/platform/limits/)与[计费](https://developers.cloudflare.com/workers/platform/pricing/)列出 Free 每日 10 万请求、每次 10 ms CPU、128 MB 内存。流式读写降低内存占用，仍须实测大邮件、Cron 和峰值 CPU。Paid 账户每月最低 5 美元，超出包含量另计。
- [R2 Standard](https://developers.cloudflare.com/r2/pricing/)每月免费 10 GB-month、100 万次 A 类和 1000 万次 B 类操作，互联网出站免费。超量按存储和操作计价。扫描、提示和失败标记也产生操作。桶不应公开，元数据受 [8192 字节上限](https://developers.cloudflare.com/r2/platform/limits/)约束。
- [Queues 限制](https://developers.cloudflare.com/queues/platform/limits/)和[价格](https://developers.cloudflare.com/queues/platform/pricing/)列出消息上限 128 KB、Free 每天 1 万次操作、保留 24 小时。成功的小任务通常写、读、删除共 3 次，重试增加读取。Paid 每月含 100 万次操作，超量每百万次 0.40 美元。低量个人使用在账户剩余额度内预计新增 0 美元，实际取决于同账户其他服务、垃圾邮件和积压。
