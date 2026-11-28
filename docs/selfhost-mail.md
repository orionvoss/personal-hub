# 自有服务器域名邮箱：Mox 与 Personal Hub

本页对应单人自用邮箱。Mox 运行在自己的 Linux 服务器上，接收外部 SMTP、保存原件，并通过目标域名 MX 直接投递。Gmail 和 Outlook 仍由原服务托管；cloud-mail 适配器保留为已有来源。本轮没有授权修改真实 DNS、读取旧邮箱或切换生产。实际验证结果单独记录在 [阶段交付清单](history/35-mail-next-stage.md)，下面的安装模板本身不是生产验收证明。

## 组件和权威

只新增 **Mox v0.0.17 + 本仓库收件人响应补丁 1** 一个成熟邮件组件，复用现有 Rust Hub、SQLite 和 HTTPS 入口；不增加独立业务服务、外部数据库、搜索集群、杀毒守护程序或必需的发信中继。Mox 集成 SMTP、IMAP、队列、重试、DKIM 和垃圾邮件过滤。选型参考 [官方安装](https://www.xmox.nl/install/) 与 [源码 v0.0.17](https://github.com/mjl-/mox/tree/v0.0.17)。版本固定便于复验，后续升级另行核对发布说明。

实际同域多收件人 SMTP 测试发现：上游 v0.0.17 在同一事务出现 250/451/550 时，未保存失败收件人的真实响应，错误变成无状态码的临时失败。[一行补丁](../deploy/mail/mox-v0.0.17-recipient-response.patch) 在失败分支保留该响应，使永久失败按真实状态退信、临时失败继续重试。2026-11-11 查阅时最新正式版本及 main 均仍含该遗漏；没有向上游发消息或创建 issue。不能用拆成不同域名的测试绕开此缺陷，也不能把上游原版当作本次已验收构建。

| 内容 | 权威与恢复 |
|---|---|
| 邮件原始 MIME、附件、IMAP 文件夹与旗标 | Mox 的数据目录；Hub 保存可取得内容的副本 |
| SMTP 接管、每收件人队列、暂时失败和退信 | Mox；Hub 只观察真实队列结果，不通过 Sent 推断送达 |
| Hub 草稿、显式发送请求、冻结内容、未知结果、客户端收据 | Hub SQLite；同步或重启不会另发一封 |
| 邮箱登录凭据 | Mox 保存密码验证资料；Hub 用独立 mail key 加密保存连接凭据和开户恢复封套 |
| 本地整理、跨模块关联、Android 缓存 | 各自沿用现有 Hub/客户端合同 |

Hub 通过配置固定的 IMAP 获取 `BODY.PEEK[]`，完整保存实际 MIME/附件且不因读取标已读。身份为邮箱、UIDVALIDITY、UID，移动后的旧身份标记来源缺失、新身份重新导入，Internet Message-ID 不作为去重主键。全量扫描按 UID 范围分页，空 UID 区间不会提前结束；完整扫描成功后才判定缺失。Mox 仍拥有其索引，Hub 的全文搜索只覆盖同步完成的副本。

发送使用 [Mox WebAPI](https://pkg.go.dev/github.com/mjl-/mox@v0.0.17/webapi) 的 `Send` 与 `SaveSent:true`。To/Cc/Bcc 均属于冻结请求；Bcc 参与信封投递且不会出现在外发 MIME 的 Bcc 头。回复关联原 Message-ID；正文和实际附件仍是明确提交的草稿内容。草稿在 Hub 保存，自建来源不提供“保存原邮箱草稿”按钮。

## 固定安装输入

以下命令是未来在新安装路径上执行的示例，不会由阅读文档自动执行。先部署 Hub 本体，见 [部署说明](deployment.md)。邮件目录与 Hub 数据库目录分开；Mox 非特权子进程使用与 Hub 相同的专用系统用户 `personal-hub`，使 Hub 能访问官方管理 socket 和受控配置，无须赋予 Web 请求任意 sudo 权限。该用户必须可遍历所有父目录，不能把安装放在不可遍历的 `/root` 内。

Linux x86_64 在有 Bash、Git、curl、tar 的构建机执行：

```sh
# 目录必须不存在；所有编译器/缓存/源码都限制在这个目录内。
scripts/mail-build-mox.sh /absolute/new/mox-build
cat /absolute/new/mox-build/BUILD-MANIFEST.txt
# 把构建产物和清单按正常发布流程放到服务器新安装目录。
```

脚本固定源码归档 SHA-256 `22f0d7deeaef6e8bae21f98e37ebcff7d18499591638b89eff484eb7fd06ea37`、官方 Go 1.27.4 归档 SHA-256 `7226736c2339719cda28fbf3a54d71aa63bcefe376e98cef00034268dab24840`，校验后应用补丁，使用 vendored 依赖运行上游 smtpclient/queue 测试，再构建静态 Linux amd64 二进制。无需把 Go 安装到生产服务器或系统 PATH。清单记录源码、工具链、补丁与运行二进制摘要；`mox version` 的 devel 标记保留其为本地构建的事实。其他架构单独构建验证，不能套用 amd64 摘要。

`mail-download-mox.sh` 仅保留上游未补丁版的固定下载，供问题复现/比较，不是生产安装入口。下载完整性摘要不是独立发布者签名。升级前核对新上游版本是否包含同等修复；运行同域混合响应及队列回归后，才决定移除补丁，不能用无补丁二进制覆盖已验收版本。

在**全新、私有、可写**的邮件目录中使用 Mox 官方初始化入口，示例域名须换为所有者指定的域名：

```sh
cd /srv/personal-hub-mail
./mox quickstart -existing-webserver -hostname mail.example.com owner@example.com personal-hub
```

quickstart 生成配置与密钥，并提供 DNS 建议；其显示的初始凭据只保存在本人密码管理器，不能重定向到普通日志或提交 Git。核对生成的账户名，后续 `Postmaster.Account` 必须引用它。域名不能只写入 Hub 白名单：须在 Mox `domains.conf` 中真实配置；新增域名用官方 `config domain add`，新增地址可由下述 Hub 开户或官方 `config address add` 管理。命令参数见 [官方命令参考](https://www.xmox.nl/commands/)。

使用 [静态配置模板](../deploy/mail/mox.conf.example) 对照生成结果，保留生成的 `domains.conf`、DKIM 密钥与账户数据。sconf 使用制表符缩进；静态配置修改后需重启，动态配置由 Mox 检测重载。完整字段以 [官方配置参考](https://www.xmox.nl/config/) 为准。模板使用 `config/` 与 `data/` 分离布局；把 quickstart 的生成路径与 `DataDir`、证书相对路径核对一致，不能盲目覆盖已有配置。

默认只公开 SMTP 25；IMAP 1143、WebAPI 1080 绑定字面 `127.0.0.1`，仅同机 Hub 使用。无需公开管理页面、WebAPI、IMAP 明文端口。WebAPI 基址为 `http://127.0.0.1:1080/webapi/v0/`；配置校验仅允许 HTTPS 或字面回环 HTTP，IMAP 非 TLS 同样仅允许字面回环。跨机部署必须配置受信 TLS，不关闭证书验证。默认没有 transport/smarthost，Mox 按 MX 直接投递。

将 [Hub 环境模板](../deploy/mail/personal-hub-mail.env.example) 的字段合入私有配置。`HOSTED_DOMAINS` 只允许已托管域名，客户端不能提交任意 IMAP/API 主机或可执行路径。控制程序路径和静态配置路径必须由管理员指定。每个 Hub 开户账户保留 720 小时 retired queue 结果；连接已有账户时，管理员应在其账户段配置 `KeepRetiredMessagePeriod: 720h`。关闭或过早清理该保留期会使投递结果变成无法核对，不会被当作成功。开户会给新账户配置此字段，并做配置校验、文件/父目录同步及条件恢复；不要与管理员手工编辑 `domains.conf` 并发进行。

启动前用目标版本执行 `mox -config /srv/personal-hub-mail/config/mox.conf config test`。复制 [systemd 模板](../deploy/mail/personal-hub-mail.service) 并核对路径后，再由管理员加载/启动。正常 `serve` 的 root 父进程绑定端口后启动降权子进程；模板不把 root 身份传给 Hub。Mox 启动时会维护自己目录权限，目录中不得混放 Hub 数据或其他项目。日志级别保持 `error`，禁止 `traceauth`/`tracedata`；即使错误日志也按私有邮件运行记录保护。

## DNS、TLS 与发信身份

[DNS 模板](../deploy/mail/dns.zone.example) 全部使用保留示例地址，不能原样发布。实际值由所有者在生产切换时确认：

1. `mail.example.com` 的 A 指向服务器可用 IPv4，域名 MX 指向该主机名；只在 IPv6 收发与 PTR 均核对后加 AAAA。
2. 地址所属服务商设置 PTR 指回同一主机名，并核对正向解析。入出站 TCP 25 可用是本任务实施前提，未称为真实网络测试结果。
3. SPF 准确包含实际发件出口；Mox 生成的 selector、DKIM 公钥 TXT 与本地私钥匹配。只发布公钥，不上传私钥。
4. 初期 DMARC `p=none` 用于核对对齐及报告，确认所有合法发件路径后再收紧；报告收件箱必须实际存在。使用 `mox config dnsrecords`/`dnscheck` 核对建议和已发布值。
5. SMTP STARTTLS 证书覆盖 `mail.example.com`；模板引用 `config/tls/fullchain.pem`、`privkey.pem`。Hub 的 HTTPS 域名证书不一定覆盖邮件主机名，须单独核对 SAN。由已有 ACME/证书管理流程续期；读取者与更新权限见下文。若用 Mox 自己的 ACME，先按官方文档协调 443 与现有 Caddy，不能让两个服务争抢同一端口。

### SMTP 证书文件与续期权限

此方案中 **Hub 的 `personal-hub` 用户也必须能读取 SMTP 证书和私钥**：Mox 正常启动可由 root 预打开 TLS 文件，但 Hub 开户会以自身 UID 执行 `mox config test`，该命令同样加载并校验证书/私钥。只保证 root 可读会出现“邮件服务能启动，Hub 却无法完成开户”的权限错误。这与 Hub 本身的 `mail.key` 是不同密钥，均不向客户端或日志输出。

不要直接引用或符号链接 Caddy 私有数据目录中的证书，也不要为此放宽整个 Caddy 数据目录权限。由有权读取证书的本机管理员/续期 hook，将覆盖邮件主机名的一对证书与私钥复制到 Mox 独立配置目录。以下仅为未来部署命令，`/absolute/private/acme/` 必须替换为实际证书来源；先完成 quickstart，确保 `config/` 已存在：

```sh
sudo install -d -o personal-hub -g root -m 2750 /srv/personal-hub-mail/config/tls
sudo install -o personal-hub -g root -m 0640 /absolute/private/acme/fullchain.pem /srv/personal-hub-mail/config/tls/fullchain.pem
sudo install -o personal-hub -g root -m 0640 /absolute/private/acme/privkey.pem /srv/personal-hub-mail/config/tls/privkey.pem
```

首次由 root 启动 Mox 后，它会把自己的 `config/`、`data/` 设为运行用户可访问的专有目录；所有父目录仍须可遍历。随后以 **与 Hub 一样的 UID** 核对配置与 TLS 读取权限，不读取或打印私钥内容：

```sh
sudo -u personal-hub /srv/personal-hub-mail/mox -config /srv/personal-hub-mail/config/mox.conf config test
```

续期 hook 必须保留 `personal-hub:root` 所有者、证书/私钥 `0640` 和目录 `2750`，不能把新私钥留成 `root:root 0600`。在暂停新开户的维护窗口成对更新，私有保留上一对；以上述 UID 验证成功后再重启 `personal-hub-mail.service`。验证失败先恢复上一对，不能重启到不匹配或不可读的文件；验证恢复后才重新开放开户。Mox 的启动权限整理不会在每次启动时无条件递归修正所有文件，因此续期流程必须自行保持这些权限。Caddy 自身 HTTPS 续期仍由其原有服务负责；这里明确复制的仅是 Mox 所需证书。

不开放匿名转发；入站 25 只接收已托管的地址。第三方中继不是默认依赖。垃圾邮件策略保留官方生成配置，不为通过演示而全局禁用验证。

## 开户、重连与投递状态

在网页或 Android 创建 `provider:"hosted", config_id:"hosted"` 连接后，选择允许的域名与本人地址。`POST /mail/accounts/{id}/hosted/provision` 接收 `{request_id,base_version,address}`。客户端先持久冻结整个请求，服务端在调用 Mox 前持久保存随机凭据封套与目标。相同键只能恢复同一账户/地址/身份/世代，成功重放原 `{mail,sequence}`；持久 claim 后的失败保留未知请求，不能换 ID 另开户。Hub 不接管或重置已有非 Hub 账户密码。

Hub 开户的密码不显示给用户。断开后，`POST .../hosted/authorize` 使用相同地址与空密码，从加密封套重新连接；它仅验证原密码，不重置邮箱。已有 Mox 账户可经该 POST 的私有正文提供当前密码，密码不进入 URL、快照、日志或 MCP。Hub 断开/禁用连接不会删除 Mox 邮件或取消已经提交的 SMTP 队列。删除/重命名地址等服务器级管理使用本机 Mox 管理入口。

| 操作状态/phase | 含义 |
|---|---|
| `accepted / smtp_queued` | Mox 已接管，至少一个收件人仍在队列 |
| `accepted / smtp_deferred` | 遇到临时失败，Mox 继续按 SMTP 重试同一队列项 |
| `accepted / smtp_partial_failure` | 部分收件人已永久失败，其他仍在投递或无法核对；不能整封重发 |
| `confirmed / smtp_delivered` | 所有目标下一跳 SMTP 接受；不保证进入收件箱或被阅读 |
| `failed / smtp_failed` | 所有目标已离开队列，至少一个永久失败；其他人可能已收到 |
| `accepted / smtp_unobserved` | 保留记录不可得，结果不明；缺失记录不等于送达 |

状态在明确同步时观察 Mox 官方队列/retired 记录，并发布独立 delivery effect。退信以 Mox 实际生成的邮件进入邮箱并随同步展示。未知 HTTP 结果不会自动重试 `Send`；固定 Message-ID 仅用于核对，不承诺 SMTP 在所有故障下绝对一次。Hub 的人工重试须继续明确告知重复投递风险。

## 备份、恢复和升级

备份必须覆盖两份权威，不能只导出 Hub JSON。Mox 备份含原件、邮箱索引、投递队列与配置；Hub 备份含草稿、冻结请求、收据和加密凭据。Hub mail key 单独安全备份；失去该 key 无法解开开户恢复封套。Mox 配置中的 DKIM/TLS 私钥、密码验证资料和邮件内容同样是秘密。备份目录为私有，复制到异机前用本人已有加密备份机制加密；不要把未加密归档上传或纳入 Git。

Mox 官方 `backup`/`verifydata` 用法见 [命令参考](https://www.xmox.nl/commands/)，升级注意事项见 [FAQ](https://www.xmox.nl/faq/)。一致切点建议如下：

1. 停止 Hub 接受新邮件动作，保存并校验 Hub 的一致备份；不删除未确认请求。
2. 对运行中的 Mox 执行 `mox -config ... backup /absolute/new/private/backup`。若需要与停写 Hub 对齐的最终切点，在短维护窗口优雅停止 Mox，再把完整 `config/`、`data/` 和被配置引用的外部密钥复制到另一个全新私有备份目录；不要对停机实例调用依赖运行中 socket 的 `backup`，也不把不同时间的两份备份拼接。SMTP 对端会重试暂时不可达。核对备份包含配置、密钥、账户和队列，而非仅导出的收件箱。
3. 在独立副本上运行目标版本 `verifydata`，核对邮箱数、每文件夹消息数、原件 SHA-256、附件字节、待投递 ID 和 retired 记录。验证过程可能触发目标版本的数据升级，不对唯一备份运行。
4. 恢复到新目录，保持 Mox 原账户身份、UID 状态与 Hub 数据库相匹配，保留原 mail key；先离线验证，再让唯一一套 Mox 接收/投递。不要同时运行原库与恢复库造成双重发件。
5. 恢复 Hub 时沿用正式恢复/换世代流程，客户端重新基线但保留草稿和未知请求。有差异先核对 Mox 队列与收据，不能以“恢复完成”为理由重新执行发送。

升级固定新版本与摘要，先备份并在副本上验证，再优雅停止服务、切换二进制并启动。保留旧版本二进制、升级前成对备份和配置。若新版本已迁移数据，回滚必须恢复配套旧数据副本，不能用旧二进制直接打开新格式。发生故障时先暂停新提交，保全故障后新增邮件和队列；回滚会跨过的消息必须逐一核对和补收，不能静默丢弃。已被外部 SMTP 接受的邮件不能撤回。

## 后续 cloud-mail 迁移

生产迁移另外取得授权，先导出清单和能够取得的实际内容，保持旧服务在线。以源账户 ID、源邮件 ID、实际内容散列记录迁移台账；Message-ID 仅辅助识别，重名/重复不能直接覆盖。先导入小批到隔离目标文件夹，核对数量、时间、地址、正文、附件、已读与删除语义，再按批次导入、记录目标身份并复验。只在本人确认后调整 DNS，保留旧入口与切换窗口以收敛迟到邮件。

cloud-mail 未保存的原始 MIME 不能补造为原件；如果为导入生成 MIME，必须保存来源 JSON/附件和“由源字段重建”的标记，不能冒充原邮件。回滚 DNS 前核对新旧两边新增邮件，保持迁移台账防止重复；不自动删除任一边的数据。

## 隔离复验与资源预算

`scripts/mail-hosted-fixture.sh` 使用 `localserve -initonly` **只生成合成配置**，运行的是正常 `serve`，不是会绕过验证的 localserve runtime。`scripts/mail-smtp-fixture.py` 提供只绑定回环的 DNS/SMTP 对端，所有 `.test` 名称解析到回环且不转发 DNS。正常 Mox 使用私有测试 resolv.conf；不要把真实服务器 `/etc/resolv.conf` 改为这个测试端点。`check` 验证入站、实际附件、直接 MX 出站、Bcc、暂时失败、永久失败、DSN 与拒绝匿名中继；`resume` 在 Mox 重启后释放同一个暂时失败队列项并观察重试。

测试需要 Linux root 创建私有 mount namespace/chroot 并绑定回环 25/53，Python 3 仅为开发测试依赖。没有 Python 时可用现有 uv 在忽略目录内安装独立运行时，不安装系统 Python。每个命令在独立终端运行，保留正在运行的对端；端口冲突时先核对自己的旧测试实例，不终止不明进程：

```sh
# 终端 1，root：仅受控对端，目录内都是合成数据。
python3 scripts/mail-smtp-fixture.py serve --state /root/Project/target/mail-hosted/smtp-proof
# 终端 2，root：正常 serve，记录输出的 runtime。
PERSONAL_HUB_TEST_MOX_BINARY=/absolute/new/mox-build/mox scripts/mail-hosted-fixture.sh
# 终端 3：先 check；需要 Hub 正式配置时再添加保留的 .test 托管域。
python3 scripts/mail-smtp-fixture.py check --state /root/Project/target/mail-hosted/smtp-proof --runtime /tmp/personal-hub-hosted.FIXTURE
/tmp/personal-hub-hosted.FIXTURE/mox -config /tmp/personal-hub-hosted.FIXTURE/mox.conf config domain add mailbox-fixture.test mox
/tmp/personal-hub-hosted.FIXTURE/mox -config /tmp/personal-hub-hosted.FIXTURE/mox.conf config address add occupied@mailbox-fixture.test mox
```

`check` 到达 checkpoint 后，用同一实例的官方 `mox ... stop` 优雅停止并等待退出；终端 2 用 `scripts/mail-hosted-fixture.sh --resume /tmp/personal-hub-hosted.FIXTURE` 重启，随后终端 3 运行相同参数的 `resume`。脚本只接受带本轮标记的测试目录，不更改宿主 `/` 权限、真实解析或服务。保留测试目录用于重启；全部核对完才由操作者对这个确切目录做清理。

2026-11-11，固定补丁构建 SHA-256 `0dc196abf6683d6442293d3c89d68d1ff5369d18313467649a7b8cc083eb5a9a` 的两次独立链接产生相同摘要；上游 `smtpclient`、`queue` 测试通过。正常 Mox 的实际回环 SMTP 测试通过入站/IMAP原字节、匿名中继拒绝、同域250/451/550分收件人状态、匹配DSN、Bcc隐藏与附件，以及两收件人已接受后DATA451保持队列。重启后原收件箱与队列仍在，仅调度原ID便完成临时失败和DATA失败的续投。Hub真实适配器另测开户冲突纠正/幂等/重连、IMAP操作、回复转发、真实队列effect和备份恢复；详细证据归入阶段台账。这些均是合成地址的隔离验证，不代表真实外部投递或生产切换。

700 MB 是整机预算，不是给 Mox 单独的额度。[共享 slice 模板](../deploy/mail/personal-hub.slice) 设置本次验收采用的应用预算：Hub/Mox/HTTPS 入口同组限一核、应用总 MemoryMax 600,000,000 字节，留余量给系统；Mox `GOMEMLIMIT=220MiB` 只是 GC 目标，不是完整 RSS 上限。必须测量整组峰值、常驻、CPU、磁盘、swap/OOM、并发同步/附件/队列/重启场景，不能引用官方最低内存或旧 Hub 测试宣称达标。邮箱大小和历史索引会影响内存、磁盘与全量同步耗时；测量记录应标明样本大小、邮件/附件数量、负载和限制。最终实测数值以阶段交付证据为准。

### 把三个服务实际加入同一 slice

Mox unit 已含 `Slice=personal-hub.slice`，Hub 与现有 Caddy 还须分别安装 [Hub drop-in](../deploy/mail/personal-hub-slice.conf) 和 [Caddy drop-in](../deploy/mail/caddy-slice.conf)，只安装 slice 文件不会自动约束它们。以下示例在仓库或解包发布包根目录执行，假定系统 unit 名分别为 `personal-hub.service`、`personal-hub-mail.service`、`caddy.service`；使用其他名称时须修改对应 drop-in 目录。先核对没有同名自定义文件，再安装；已有配置不得直接覆盖。Caddy 若还服务其他站点，整组额度也会包含这些站点，须计入同一预算。

```sh
sudo install -m 0644 deploy/mail/personal-hub.slice /etc/systemd/system/personal-hub.slice
sudo install -d -m 0755 /etc/systemd/system/personal-hub.service.d /etc/systemd/system/caddy.service.d
sudo install -m 0644 deploy/mail/personal-hub-slice.conf /etc/systemd/system/personal-hub.service.d/20-mail-slice.conf
sudo install -m 0644 deploy/mail/caddy-slice.conf /etc/systemd/system/caddy.service.d/20-mail-slice.conf
sudo systemctl daemon-reload
# 在已核对配置及备份的维护窗口执行；仅 reload 不会移动现有进程到新 slice。
sudo systemctl restart personal-hub-mail.service personal-hub.service caddy.service
systemctl show -p Slice -p ControlGroup personal-hub.service personal-hub-mail.service caddy.service
systemctl show -p MemoryHigh -p MemoryMax -p MemorySwapMax -p CPUQuotaPerSecUSec personal-hub.slice
```

三个 unit 的 `Slice` 都应为 `personal-hub.slice`，各 `ControlGroup` 都应位于该 slice 下；系统自动生成的父级 `personal.slice` 属于 systemd 按连字符命名展开的正常层次。额度应分别为 520000000、600000000、0 和一核的 CPU quota。drop-in 不改变 Hub/Caddy 的用户、证书位置或原有沙箱设置。此处只有未来配置步骤，本轮不会操作主机的 systemd 或真实证书。

联合资源场景位于 `tests/device_sync/mail/http/hosted/resources.rs`，使用独立 Hub 数据库，正式配置的三来源适配器、十份不同的2MiB附件和实际SMTP对端；它检查外发和Sent中的附件散列，并通过实际Caddy TLS读取大于25MiB的原件。`scripts/mail-resource-check.sh` 在**已经设置内存/CPU上限的 transient cgroup 内**启动它自己的Mox、SMTP/DNS对端和测试驱动；测试内启动Hub和Caddy，结束时只清理自己启动的进程。运行前给它独占测试端口，编译不计入运行资源。报告包含整组内核峰值、OOM/swap/CPU和进程RSS，整组还包括测试端开销。

2026-11-11 的正式联合验收通过：限制读回为 CPU 0、`cpu.max=100000 100000`、`memory.max=599998464`、`memory.high=519999488`、swap 上限 0；组峰值 **357,904,384 字节（341.3 MiB）**，high/max/oom/oom_kill/oom_group_kill 均为 0。覆盖 43 封 Graph、5 封 Gmail、真实 Hosted 入站与十份 2 MiB 附件发件、三来源并发同步、Sent 和外部 SMTP 的附件散列、实际 Caddy HTTPS 原件读取。启动阶段组内当前值为 51,744,768 字节，读取后静置 3 秒为 297,738,240 字节，后者含测试数据与文件缓存，不能称为长期常驻 RSS。总 CPU 时间 4,440,255 微秒，测试 24.45 秒、退出码 0。

首轮暴露真实大附件发送失败：URL 编码 JSON 超过 Mox 表单解析上限。Hosted 改用官方 multipart 附件上传，减少 base64/URL 编码副本；完整 MIME 限额统一为 32 MiB。修复后重新执行得到上述结果，首轮失败仍保留。原始分阶段 JSON、cgroup 限制/事件和二进制摘要位于本地忽略目录 `target/mail-hosted/resource-600mb-2/`，首轮为 `resource-600mb-1/`；完整口径、复现命令和局限见[资源记录](performance.md#三来源邮件与自建-smtp-的联合资源验收)。这证明该明确样本满足应用预算，不代表长期大邮箱或生产公网已经验收；真实 OAuth、真实收件地址及生产部署仍需本人参与。
