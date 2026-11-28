# 自建域名邮箱

自用域名的邮箱原件与用户账户由 Mox 保存，Personal Hub 通过只读 IMAP 同步。公网 TCP 25 接收入站 SMTP 并提供 STARTTLS，IMAP 只监听 `127.0.0.1:1143`。先用私有夹具核对代码，再在授权的 VPS 验证 DNS、证书及恢复。此前收发测试记录保存在[邮件阶段归档](history/35-mail-next-stage.md)。

## 固定安装输入

Linux x86_64 使用 Mox 上游安装页所列的固定预编译包。脚本检查 SHA-256，并在新路径发布已核对的文件。现有二进制版本与配置应随备份保留。可从[Mox 上游安装页](https://www.xmox.nl/install/)核对发行链接。

~~~sh
scripts/mail-download-mox.sh /srv/personal-hub-mail/mox
~~~

在独立目录运行上游 `mox quickstart` 初始化域和首个邮箱。用 [mox.conf 模板](../deploy/mail/mox.conf.example) 配置监听和证书。保留生成的域和账号配置。正式运行可使用 [systemd 服务模板](../deploy/mail/personal-hub-mail.service)。Mox 的 root 父进程绑定 25，服务进程降权到配置中的 `personal-hub` 用户。Hub 同样以 `personal-hub` 运行，以便通过仅所有者可访问的 Mox 控制 socket 执行开户。

## DNS、证书和出站限制

按[入站 DNS 模板](../deploy/mail/dns.zone.example)配置实际 MX 与地址。将 SMTP 证书全文及私钥提供给 Mox 的受限配置目录。续期后重新载入正式 Mox，并通过外部 SMTP STARTTLS 连接验证域名与证书链。

静态模板关闭自动发送 DMARC 和 TLS 报告，并定义 `no-outbound` 失败传输。在 `domains.conf` 根级加入以下全局路由，检查现有账号和域名有无更早匹配的出站路由。

~~~yaml
Routes:
	-
		Transport: no-outbound
~~~

防火墙按部署实际服务身份阻止 Mox 主动连接外部 TCP 25、465 和 587。保留已建立入站连接的返回流量。部署验收应核对对外提交端口关闭、匿名中继拒绝、异常收件后的队列状态和自动报告开关。

## 开户和连接

将 [Hub 邮件配置模板](../deploy/mail/personal-hub-mail.env.example)中的 IMAP、托管域、CLI 路径和配置文件路径填入私有服务环境。配置 IMAP 与域名即可连接已有邮箱，同时配置 CLI 与配置文件可打开网页一键开户。保留服务器独立邮件密钥。

创建地址前核对域名白名单和已有账号。相同请求键重放原开户结果。开户请求及加密凭据持久保存，CLI 与 IMAP 连接分别校验成功后发布 ready 状态。由 Hub 创建的邮箱可使用留存凭据重连。独立已有账号需要用户提供对应凭据。

## 备份与恢复

分别保存 Hub 备份、其邮件密钥，以及 Mox 数据目录、配置和证书密钥。Hub 备份包含已取得的 MIME 和附件以及加密凭据。Mox 的恢复由上游运维流程完成。在隔离环境分别恢复后，核对账户、入站、IMAP 同步、原件与附件字节。旧 cloud-mail 若需要迁入，先另行只读导出，再导入专门的 Mox 归档邮箱。对比条数、时间、附件和摘要，并标明缺原件的迁移副本。

## 私有夹具复验

在 WSL 的项目根目录用校验过的预编译包启动隔离 Mox，记下脚本输出的配置路径。测试监听仅为回环 1025 与 1143。

~~~sh
PERSONAL_HUB_TEST_MOX_BINARY=/absolute/path/to/mox scripts/mail-hosted-fixture.sh
~~~

在另一终端用这次生成的专用配置运行显式测试。

~~~sh
PHUB_TEST_MOX=1 PHUB_TEST_MOX_CONFIG=/tmp/personal-hub-hosted.FIXTURE/mox.conf \
  scripts/dev-env.sh cargo test --locked --test device_sync \
  mail_hosted_actual_provision_receive_reconnect_and_backup -- --ignored --nocapture
~~~

场景覆盖占用地址拒绝、幂等开户、既有账号重连、实际回环 SMTP 入站、IMAP 原 MIME 和附件、来源已读状态、Hub 本地标签及归档、备份与恢复。独立资源夹具可用同一正常模式 Mox、Caddy 和三来源收信运行。目标 VPS 容量、DNS 和证书部署仍需按上线流程核对。

### 把三个服务实际加入同一 slice

联合资源验收按实际单位配置 Hub、Mox 与 Caddy 使用同一 systemd slice。Mox 服务模板已有 Slice 字段。Hub 与 Caddy 的 drop-in 及内存限额见 [deploy/mail](../deploy/mail)。将三个进程的 cgroup 路径与内存上限纳入验收记录。
