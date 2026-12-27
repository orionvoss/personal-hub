# Linux 安装、升级与恢复

本页维护 Hub 云服务器＋网页的安装入口。Hub 是 Rust 主程序和内置原生网页；自建邮箱使用 Cloudflare Email Routing 和独立 Worker，配置、灰度及回滚见[自建邮箱部署](selfhost-mail.md)。Gmail/Outlook 的官方应用配置见[OAuth说明](mail.md#gmail-与-outlook-oauth-只读授权)，它们不依赖本机 SMTP 25。有限安装脚本使用 Bash、GNU coreutils、util-linux 的 `flock` 和 `curl`，生产无 Python／Node 依赖。Hub 二进制须与目标 Linux 架构、glibc/OpenSSL 运行库匹配，并安装 CA 证书。systemd、Caddy 提供模板，早期阶段台账归档在 Git 标签 `archive/milestone-reports-2026-11`；不代表已部署真实公网或切换真实邮箱。

## 生成或取得发布包

在源码目录按现有工具链构建，网页资源会编入二进制：

```sh
cargo build --release --locked
scripts/package-release.sh \
  --binary "$(pwd -P)/target/release/personal-hub" \
  --version local-build \
  --output /absolute/existing-directory/personal-hub-local-build.tar.gz
```

输出必须是新文件。包中只有指定二进制、有限安装脚本、部署模板、当前文档白名单、VERSION、SOURCE.txt 和 SHA256SUMS；不复制 `.git`、数据库、WAL/SHM、日志、环境、密钥、备份或其他 target 内容。源码生成方式和源码修订记录在 SOURCE.txt；工作区有改动时标记 dirty，不把它称为某个干净提交的可复现构建。摘要用于传输完整性，不是发布者签名。

在私有新目录解包，进入包内目录后执行 `sha256sum --check SHA256SUMS`。正式安装前确认包来自可信源码／发布渠道；不要运行来历不明的安装脚本。也可直接从源码目录安装刚构建的二进制。

官方 Linux x86_64 发布包由 GitHub Actions 的 **Publish Linux release** 手动生成。选择 `main` 运行，工作流在 Ubuntu 24.04 先运行 `scripts/check-server.sh`，通过后构建并把预编译包和 `personal-hub-linux-x86_64.sha256` 发到公开 Release。手工发布使用相同约定，Release 标签、打包的 `--version` 和 `personal-hub-<标签>.tar.gz` 中的标签一致。在压缩包所在目录用 `sha256sum` 对压缩包文件名生成校验附件。每个标签发布一次，修订使用新标签。

2026-12-25 通过 GitHub 匿名仓库接口核对，`orionvoss/personal-hub` 为公开仓库（`private=false`、`visibility=public`）。Hub 与 Agent 安装升级脚本依赖公开的 `releases/latest/download/` 校验清单和 `releases/download/<标签>/` 发布包，当前可见性与免鉴权下载前提一致。改为私有前需重新安排发布包分发。

## 首次安装与初始化

选择一个规范绝对路径，其父目录已经存在，安装前该路径不存在。无需 root；以未来运行服务的同一 Linux 用户执行。目录默认 0700、配置和密钥 0600，不给组或其他用户读取权限，也不接受符号链接路径。系统服务使用专用用户时，先由主机管理员准备其可写父目录，再由该用户执行安装；不要把 root 所有的安装目录直接交给另一个服务用户。

```sh
# 在源码目录：显式传入构建产物；发布包可省略 --binary。
scripts/install.sh --prefix /absolute/private/personal-hub \
  --binary "$(pwd -P)/target/release/personal-hub" --version initial
/absolute/private/personal-hub/bin/personal-hubctl diagnose
```

首次安装只写程序、模板与配置，**不创建数据库、不初始化访问密钥、不生成邮件密钥、不启动服务**。布局为：

```text
prefix/
  bin/personal-hubctl     # 指向当前版本的管理入口
  current                # 原子切换的版本链接
  releases/<版本-摘要>/   # 保留二进制、脚本、模板和当前文档
  config/personal-hub.env # 私有配置
  config/mail.key        # 用户明确生成后才存在
  data/                  # 默认数据库及 SQLite 辅助文件
  backups/ restores/     # 显式备份与新路径恢复
  run/ logs/             # 管理锁、精确进程记录、私有服务日志
```

编辑 `config/personal-hub.env`。格式是逐行 `KEY=原文`，不加引号、不写 `export`、不使用 `$变量`、反引号或 shell 替换；解析器不执行配置代码，只允许列出的应用变量。值中的空格按原样保留，空值视为未设置。管理入口以该文件为唯一应用环境来源，不继承调用 shell 的 `PERSONAL_HUB_*` 值。数据库路径保持在安装前缀内；主站监听仅支持 `127.0.0.1:端口` 或 `[::1]:端口`。

然后在本机交互终端明确初始化：

```sh
/absolute/private/personal-hub/bin/personal-hubctl owner init
/absolute/private/personal-hub/bin/personal-hubctl mail-key
/absolute/private/personal-hub/bin/personal-hubctl start
```

新版本的访问密钥以 `phubk2_` 开头。已有实例保留原密钥，新实例按需[初始化](operations.md#本机密钥与会话管理)。访问密钥只显示一次，由所有者单独保管，不能重定向到普通日志。`mail-key` 使用系统随机源生成 32 个原始字节，以 0600 安全发布；已有文件时拒绝覆盖，也不显示字节。邮件密钥独立于访问密钥；不启用邮件可暂不生成它，其他模块仍可运行。Graph/Gmail 应用注册、只读权限与合法回调见[邮件配置](mail.md)和[OAuth说明](mail.md#gmail-与-outlook-oauth-只读授权)。该 key 须单独安全备份。自建邮箱使用独立投递令牌。网页入口为同一服务的 `/`，从首页进入各模块。

## 启停、诊断与身份管理

| 命令 | 行为 |
|---|---|
| `start` | 后台启动，等待本机 `/health`，日志写入私有 `logs/server.log` |
| `serve` | 前台运行，供 systemd 等监督程序使用 |
| `stop` | 核对 PID、进程起始时间、可执行 inode 和精确数据库路径，再发 SIGINT；不使用 killall 或强制 SIGKILL |
| `status` / `diagnose` | 报告管理进程、配置、二进制、数据库／邮件密钥是否存在，以及升级门禁；读取受管进程环境核对数据库身份，不输出环境内容、不读取日志、不打开数据库。`diagnose` 另报磁盘可用空间和最近快照时间 |
| `inspect` / `storage` / `collect-uploads` | 分别执行只读检查、按需统计和无引用上传回收，详见[本机运维](operations.md#本机诊断与存储) |
| `owner init` / `rotate` / `revoke-all` | 服务停止后执行对应正式 CLI；生成密钥的命令要求本机输出终端 |
| `owner status` | **会打开数据库，空库会初始化，已有主库会校验结构并按需顺序迁移**，不能当成无副作用诊断；同样要求服务停止 |

管理入口使用文件锁串行化操作。进程身份不符时拒绝发送信号；停机超时保留进程与记录供核对，不暴力清理。不要绕过管理入口同时启动同一个数据库；改配置、切换数据库或版本前先停止服务。`diagnose` 是安装状态检查，不宣称检查了数据库业务一致性；业务一致性通过显式备份校验完成。

`start` 是本机试运行入口，不替代监督程序。安装不会更改开机启动或主机服务。要使用 systemd，复制并人工修改 `current/deploy/personal-hub.service` 中的绝对路径和运行用户；以同一用户访问私有前缀。用户级 unit 省略 User/Group，并将 WantedBy 改为 `default.target`。模板的 SIGINT 对应程序的优雅退出，`SendSIGKILL=no` 防止超时后自动强杀。由 systemd 管理时使用 `systemctl stop/start`，不要再并行调用 `start`。权限和运行目录语义参见 [systemd.exec](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html)。

Hub 同时处理 SIGINT 和 SIGTERM。收到信号后先停止接入，HTTP 连接最多允许 10 秒传输收尾，再关闭仍阻塞的读写；已正常排空时立即继续停机，不等待满 10 秒。数据库事务及后台邮件操作仍按各自恢复流程收尾，因此这不是整个进程的统一退出上限。连接中断后的写请求须用原 request_id 核对回执；相关停机审计说明归档在 Git 标签 `archive/milestone-reports-2026-11`。

## WireGuard 内网 Agent

在 `config/personal-hub.env` 保留主站的回环监听和公网 HTTPS 源。将下例的域名和私有地址换成实际值，Agent 地址应为主服务器自己的 WireGuard IPv4。

~~~ini
PERSONAL_HUB_BIND=127.0.0.1:3000
PERSONAL_HUB_PUBLIC_ORIGIN=https://hub.example.com
PERSONAL_HUB_AGENT_ORIGIN=http://192.168.90.1:3001
~~~

- 网页和 MCP 继续经 Nginx 的公网 HTTPS 入口转到回环地址，保留主站 Host 和 Origin。公网入口屏蔽 `/health` 和 `/probe/agent/`，不转发到内网端口。
- Agent 直连上述私有地址，无需 Agent 域名、证书或反向代理。由部署环境保证流量经 WireGuard 加密并限制可达节点，禁止将端口映射或开放到公网。应用只接受 RFC1918 数字 IPv4，拒绝通配地址和端口 0。省略端口时使用 HTTP 默认端口 80。
- 同一 Hub 进程在私有地址上只提供 `POST /probe/agent/register`、`POST /probe/agent/report` 和 `GET /probe/agent/tasks`。主站不挂载这三个接口，更改 Host 也无法访问。两种 Agent 接入方式二选一。
- 启动时地址尚未就绪，Hub 每 5 秒重试绑定，主站可独立使用。其他绑定错误（如端口占用）记入日志，排除后重启 Hub。主站 `/health` 只反映主站就绪，另查日志 `private Agent listener ready` 和[探针页面](probe.md)的上报状态。

## HTTPS 入口

生产目标为 Debian 13 x86_64，最低规划 1 核、2 GB 内存和 1 GB Swap。以下均为示例，首次启用时保留 SSH 管理终端、原 Hub 密钥及升级前备份。

以下双域名步骤适用于 Agent 也走 HTTPS 的部署。使用 WireGuard 内网 Agent 时仅为主站配置 HTTPS，沿用上节的 Agent 地址。

1. 先保存编辑、关闭旧网页。hub.example.com 和 agent.example.com 的 A／AAAA 暂时都指向 B，根域和 www 不设站点，mail 保留给邮件。核对旧站已设置正确的主站 HTTPS 源。若更换主站域名，同步调整邮件提供方和本机回调 URL 至主站 /mail/oauth/callback。浏览器本地数据按源隔离，换域前先处理旧源的未确认操作。
2. 新安装请先按前文完成安装和 `owner init`。已有实例请先核对数据库版本。主库支持从 schema 30、31、32 顺序迁移到 33，备份格式 1 支持恢复 schema 30–33。确认 `bin/personal-hubctl` 指向 `current` 下的脚本。
3. 编辑私有安装前缀的 config/personal-hub.env，保留其他配置，核对以下三项。执行 `systemctl restart personal-hub.service`，用 `curl -fsS http://127.0.0.1:3000/health` 检查。

~~~ini
PERSONAL_HUB_BIND=127.0.0.1:3000
PERSONAL_HUB_PUBLIC_ORIGIN=https://hub.example.com
PERSONAL_HUB_AGENT_ORIGIN=https://agent.example.com
~~~

4. 把 current/deploy/Caddyfile 中两个站点替换为实际域名并合入外部配置，已有全局块时合并 servers 设置。移除旧的泛域名或直通规则。用 `caddy validate --config /etc/caddy/Caddyfile` 验证后执行 `systemctl reload caddy`。保留 [SNI 与 Host 一致性检查](https://caddyserver.com/docs/caddyfile/options#strict-sni-host)。Hub 拒绝 Agent 路径及健康检查，Agent 站点仅转发 POST /probe/agent/register、POST /probe/agent/report 和 GET /probe/agent/tasks，其余请求 404。不要对外开放 3000 或记录请求正文、Cookie。Rust 依据规范 Host 区分站点，忽略转发头。
5. 使用系统级单元的管理员从新版本安装一次短命令。替换示例前缀，先确认目标名称未被占用。外部命令及 Caddyfile 均不会由升级器改写。

~~~sh
install -m 0755 /srv/personal-hub/current/scripts/update-personal-hub /usr/local/sbin/personal-hub-invite
personal-hub-invite
~~~

短命令按安装名选择邀请管理，读取 systemd 单元并以服务账号执行。只在自己的终端显示链接，不录屏、不转存日志。邀请凭证为 22 位无填充 Base64URL 字符（128 位随机性），10 分钟内有效且只能兑换一次；直接在目标浏览器打开，再输入 Hub 密钥。入口授权采用 180 天滑动有效期，仅在确认有效登录身份且剩余不足 90 天时自动续期至 180 天，主动退出登录会保留入口授权。第二台设备、Cookie 清除、长期未用自然过期、主动撤销或恢复备份后，都从终端重新执行一次。入口丢失不需要网页会话来恢复。未安装短命令时，以服务账号执行 `/srv/personal-hub/bin/personal-hubctl entry invite`。

~~~sh
personal-hub-invite list
personal-hub-invite revoke 7
personal-hub-invite revoke-all
~~~

列表时间为 UTC。将 7 换成丢失设备或待撤销邀请的 ID。全部撤销也会作废未用邀请，随后可立即重新签发。日常更新仍用 `update-personal-hub` 和 `update-personal-hub-agent`。

## 双机部署准备（A 中转 + B 主控）

仓库 `deploy/dual-vps/` 提供后续双机切换所需的配置模板（本次仅在仓库内准备，不会修改真实 VPS、WireGuard、DNS、证书或线上 Caddy）。现有单机 `deploy/Caddyfile` 继续保留并可用。

- **机器 A（优化线路 VPS）**：`hub.example.invalid` 指向 A；仅建立 WireGuard（`10.66.0.1/30`，`MTU=1380`）并用内核 nftables 做 TCP 80/443 四层转发，不安装 Personal Hub、不保存 Hub 密钥与 TLS 私钥、不做 HTTPS 解密。
- **机器 B（当前主 VPS）**：`agent.example.invalid` 直接指向 B；运行 Personal Hub、Caddy 和数据库，负责 HTTPS 证书申请与自动续签，通过 WireGuard（`10.66.0.2/30`）接收 Hub 流量。根域名不指向任何服务。
- **应用配置不变**：`PERSONAL_HUB_PUBLIC_ORIGIN` 与 `PERSONAL_HUB_AGENT_ORIGIN` 保持原用途，应用程序不硬编码 A 的公网 IP。

| 模板文件 | 部署位置与用途 |
|---|---|
| `deploy/dual-vps/wg0-a.conf.example` | A 的 `/etc/wireguard/wg0.conf`（`10.66.0.1/30`、`MTU=1380`、连接 B 的 `51820` 端口） |
| `deploy/dual-vps/wg0-b.conf.example` | B 的 `/etc/wireguard/wg0.conf`（`10.66.0.2/30`、`ListenPort=51820`、`MTU=1380`） |
| `deploy/dual-vps/nftables-a.conf.example` | A 的 nftables 转发规则：公网网卡 TCP 80/443 DNAT 到 `10.66.0.2`，出 `wg0` SNAT 到 `10.66.0.1` 并做 TCP MSS clamping |
| `deploy/dual-vps/Caddyfile.b.example` | B 的 Caddyfile：Hub 站点仅 `bind 10.66.0.2`，Agent 站点仅 `bind <B_PUBLIC_IPV4>`，两侧均配 `http://` 与 `https://` catch-all `abort` |
| `deploy/dual-vps/caddy-wg.conf.example` | B 的 `/etc/systemd/system/caddy.service.d/wg.conf`，确保 Caddy 在 `wg-quick@wg0.service` 就绪后启动 |

关键边界：

1. **证书自动申请与续签**：A 转发的 TCP 80 与 443 直达 B 的 `10.66.0.2`，ACME HTTP-01 与 TLS-ALPN-01 验证流量均在 B 终止，自动续签正常。
2. **公网与隧道隔离**：B 的公网入口只绑定 Agent 站点与 `abort` catch-all，无法通过指定 Hub 域名或 SNI 访问 B 公网地址绕过 A。同时需注意 Caddy 证书缓存为进程级全局共享，HTTP 路由与 Host 匹配通过 `bind` 与 `strict_sni_host on` 按监听套接字严格隔离。
3. **Agent 接口限制**：Agent 站点保留原有路径与方法限制（仅 `POST /probe/agent/register` `16 KiB`、`POST /probe/agent/report` `512 KiB`、`GET /probe/agent/tasks` `1 KiB`）。

`current/deploy/Caddyfile` 是模板，不会自动安装或重载 Caddy。由主机管理员准备真实域名、DNS 和可达的 80／443 端口，将模板域名与 `PERSONAL_HUB_PUBLIC_ORIGIN=https://实际域名` 保持完全一致，再按主机已有流程验证并加载配置。后端保持回环 HTTP，TLS 在 Caddy 终止。Caddy 可自动申请和续期合适域名的证书，实际证书申请需要可用 DNS／网络；本次开发不申请生产证书。[Caddy 自动 HTTPS](https://caddyserver.com/docs/automatic-https)

代理保留原 Host 和 Origin。模板只对网页外壳（含 `/login.js`、`/login.css`）、静态资源和 Service Worker 启用 zstd／gzip，HTML 页面保持 `no-store`，静态 JS/CSS/SW 使用 `private, no-cache` + `ETag` 协商缓存。代理重试关闭。访问日志和外层代理应避开 OAuth 查询、HTML 预览票据及正文。Hub 主站请求体上限为 32 MiB；Agent 站点按接口分别限制为 `16 KiB`（register）、`512 KiB`（report）、`1 KiB`（tasks）。[反向代理](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy)、[响应压缩](https://caddyserver.com/docs/caddyfile/directives/encode)、[请求体限制](https://caddyserver.com/docs/caddyfile/directives/request_body)

## 升级

主库支持从 schema 30、31、32 原地升级到 33。备份格式仍是 1，旧备份在私有恢复副本上迁移。低于 30 的实例和备份仍须用对应旧版单独处理。启用自建邮箱前，先完成升级并核对[投递与恢复边界](selfhost-mail.md)。

### 从 GitHub Releases 升级

`check-update` 可在服务运行时检查官方公开 Release。报告当前安装版本、GitHub 目标标签和是否已安装该标签。默认取 GitHub 标记为 Latest 的正式版本，也可把目标标签作为参数传给两个命令。

```sh
/absolute/private/personal-hub/bin/personal-hubctl check-update
# 使用安装所属用户。systemd 部署由管理员先停止对应的 unit。
/absolute/private/personal-hub/bin/personal-hubctl upgrade-github
```

`upgrade-github` 把发布包暂存于安装前缀的私有 `run/` 目录。先按 GitHub 校验附件验证整个压缩包，再校验包内文件并调用原有升级入口，结束后清理暂存文件。VPS 只需 HTTPS 访问公开 Release，无需 GitHub 令牌、源码或 Rust。升级成功后按原方式启动服务。需要固定为刚检查的版本时，运行 `upgrade-github <标签>`。

#### systemd 实例的短更新命令

升级到包含该脚本的版本后，以管理员身份安装一次。命令从 `personal-hub.service` 读取服务账号和安装路径，适用于以专用账号直接执行 `/安装路径/bin/personal-hubctl serve` 的系统级单元。

```sh
install -m 0755 /absolute/private/personal-hub/current/scripts/update-personal-hub /usr/local/sbin/update-personal-hub
```

此后，管理员可用短命令安装 GitHub 已发布的最新版。

```sh
update-personal-hub
```

已是目标版本时直接退出。有新版时先锁定目标标签，再停止服务，以服务账号执行升级，成功后启动单元并检查 systemd 状态。升级失败且没有升级门禁时，尝试恢复先前正在运行的服务。可以用 `update-personal-hub <标签>` 安装指定版本。

### 从本地发布包升级

先取得并校验新发布包，在新目录解包。**明确停止当前服务**；systemd 实例先停止 unit，防止监督程序重启。用新包安装器升级，或通过当前控制入口指定新解包目录：

```sh
/absolute/private/personal-hub/bin/personal-hubctl stop
/absolute/private/personal-hub/bin/personal-hubctl upgrade /absolute/extracted/personal-hub-new-version
# 源码安装也可使用新源码中的 scripts/install.sh --prefix 原前缀 --binary 新二进制 --version 新标签 --upgrade
/absolute/private/personal-hub/bin/personal-hubctl start
```

升级拒绝仍运行或无法识别的进程，保留配置、数据库、邮件密钥和旧版本目录。若存在数据库，先用旧版本创建并校验一致备份，再用新版本校验该备份；全部成功后才用新版本的 `owner status` 检查兼容性并打开选定数据库，最后原子切换 current。版本标签不能与已有的相同标签／二进制摘要重复；同一二进制也可用新的标签验证升级流程。

切换前会写 `run/upgrade-blocked`。失败或中断时不自动回滚数据库、不删备份、不让旧版本默认继续启动。检查私有错误输出、当前链接及升级备份，确认新版本和数据库状态后重试新标签升级，或用下节流程恢复到新路径。不要仅通过切换 current 回滚版本，也不要未经核对删除门禁文件。没有自动删除旧版本或旧备份的命令。

如果发布包包含新版网页外壳，服务重启后由浏览器下载并校验。先保存各标签页的编辑，再从顶栏更新入口确认重新载入。[网页外壳更新](web.md#静态网页外壳)

## 可选定时备份

主库当前为 schema 33，支持从版本 30 前向迁移。安装和升级不会启用计划任务。使用服务账号执行 `bin/personal-hubctl auto-backup 7` 可单次验证。命令与其他管理操作共用排他锁，冲突时失败退出。自动备份存放在私有 `backups/automatic/auto-…`，保留次数可指定 1–999，默认 7。创建命令在发布前校验清单、快照和业务历史。创建或校验失败时不会先删除旧副本。

按以下步骤选择启用系统级 timer。

1. 从 `current/deploy/` 复制 `personal-hub-backup.service` 和 `personal-hub-backup.timer` 到 `/etc/systemd/system/`。修改服务账号、组、两处控制脚本绝对路径和保留次数，确保与主服务使用相同私有安装目录。默认每天主机时间 03:15 运行，错过后补跑。备份成功后单独执行资料回收。无需回收时去掉 `ExecStartPost`。
2. 管理员执行 `systemctl daemon-reload` 和 `systemctl enable --now personal-hub-backup.timer`。用 `systemctl list-timers personal-hub-backup.timer` 查看计划，用 `journalctl -u personal-hub-backup.service` 核查结果。备份或后续回收失败均使单元失败，回收失败不会撤回成功备份。停用用 `systemctl disable --now personal-hub-backup.timer`。
3. 轮换仅处理带同名旁置 `.ok` 标记且目录、快照、清单身份与私有权限符合要求的自动副本。按 UTC 创建名从旧到新清理，保护刚完成的副本。不要改名、替换内容或混放文件。缺标记、异常权限、链接或意外文件需要人工核查。手动、升级前、单独执行的探针备份和恢复目录独立保留。
4. 定期用下节的 `check`、`restore` 验证选定的自动备份目录，传入目录而非旁置标记。计数轮换不保证磁盘永远充足，也无法防止整盘损坏。

已初始化探针时，定时任务依次创建同名旁置 `.probe.sqlite3` 和主库目录，两库分别取一致快照，时点可能略有差异。双方验证成功后写入 `.ok`，作为一组轮换。首次未启用探针时只创建主库备份。已有探针副本后源库缺失或损坏则拒绝轮换。

恢复时按下节恢复主库，再执行 `bin/personal-hubctl probe-restore /绝对路径/auto-时间戳-进程号.probe.sqlite3 /新恢复目录/probe.sqlite3`。核对两库路径后再切换，显式配置探针路径时需一同更新。探针副本包含账单和 Agent 凭据哈希，按敏感数据保管。独立探针库用 `bin/personal-hubctl probe-backup` 和 `probe-restore 备份文件 新文件`。邮件密钥、Hub 访问密钥、运行配置、OAuth 凭据、Agent 本地凭据分别安全保管。自建邮箱的已投递原件随主库备份，未投递对象与投递密钥另见[自建邮箱指南](selfhost-mail.md)。受管配置遇到未知键直接报错，按当前模板核对。

## 一致备份与新路径恢复

```sh
/absolute/private/personal-hub/bin/personal-hubctl backup
/absolute/private/personal-hub/bin/personal-hubctl check /absolute/private/personal-hub/backups/选定备份
/absolute/private/personal-hub/bin/personal-hubctl restore \
  /absolute/private/personal-hub/backups/选定备份 \
  /absolute/private/personal-hub/restores/新的目录
```

backup 可在服务运行时使用 SQLite Backup API，包括已提交 WAL；发布前执行严格校验。备份／恢复目标必须是新路径，脚本不覆盖已有目标，不激活恢复副本。恢复成功后，先停止服务，再明确将私有配置的数据库路径改为返回的 `新的目录/database.sqlite3`，使用对应程序版本启动。恢复产生新世代并撤销旧会话；网页重新接入，MCP 使用新状态目录，旧未知请求仅供核对，不在新世代重发。

数据库备份包含资料实际文件、邮件实际 BLOB和业务历史，不只是路径。备份容器本身未加密，必须按敏感数据保管。邮件凭据保持加密，但 `config/mail.key` **不在数据库备份内**，须单独安全备份；缺失时仍可读已存邮件，复用旧凭据需要对应密钥。备份不包含安装配置、Microsoft 应用 secret 或其它主机配置，这些也须按独立机密材料保管。

## 隔离安装验收

```sh
cargo test --locked --test device_sync \
  core::install::installed_prefix_initialization_backup_restore_upgrade -- --exact
```

也可在源码工作区运行 `scripts/check-install.sh`，它转交上述精确 Cargo 测试。测试使用隔离安装，并模拟 GitHub 下载以验证检查版本、校验失败和成功升级。发布版的安装、启动、升级和备份无需 Rust 工具链，Cargo 仅用于源码构建和开发验收。

单个场景位于 `tests/device_sync/core/install.rs`，复用 `Fixture`、真实 HTTP、Serde JSON、rusqlite 和受控命令，Rust 原生 socket 在服务所在 Linux／WSL 网络空间选择端口。只在私有 `TempDir` 内建立安装前缀、模拟访问密钥和合成资料，验证首次安装不建库、诊断不打开数据库、密钥不覆盖、实际初始化／启动／HTTP 登录、合成记录、一致备份和新路径恢复、运行中升级拒绝、同二进制升级保留配置／密钥／原数据及重启读取。内容／新世代比较读取稳定备份和恢复副本。失败仅报告检查阶段、退出状态及私有夹具路径，不打印密钥、令牌或环境正文；失败或无法确认停机时保留夹具，成功后清理自建目录。不操作 systemd、Caddy 或真实公网部署。

2026-11-11 上述精确 Rust 场景通过，1 项成功、0 失败，耗时 2.86 秒；自建实例已优雅停止并由夹具清理。该次定向结果保存在本地忽略目录 `target/install-acceptance.log`，未重复运行其它场景。它证明当前安装／备份恢复／同二进制升级闭环，不构成跨版本回滚、真实公网 TLS 或长期运行性能的保证。

## 探针与远程 Agent

主服务升级保留 `personal-hub-<标签>.tar.gz` 与 `personal-hub-linux-x86_64.sha256` 约定不变，升级时如存在 `probe.sqlite3` 会额外创建 `backups/pre-upgrade-probe-*.sqlite3` 备份。探针数据库异常时，主服务仍会隔离故障并继续运行其余四个业务模块（探针接口返回 `503`）。本次升级应先更新独立 Agent，再更新主服务。远程 VPS 使用独立的 `personal-hub-agent-<标签>.tar.gz` 与 `personal-hub-agent-linux-x86_64.sha256`（专用普通用户 `personal-hub-agent`，`/etc/personal-hub-agent` 与 `/var/lib/personal-hub-agent` 均为 `0700`），安装、升级、卸载与 systemd 状态检查详见[探针文档](probe.md#发布升级与-agent-部署)。

## 目标环境上线验收

上线时由所有者指定 VPS、域名、真实测试邮箱和操作窗口。在独立路径初始化新库，保留旧前缀和回退版本。

1. 核对发布包的源码提交、架构和摘要。验证私有目录权限、反向代理配置及 HTTPS 后访问首页。确认主站只监听回环，内网 Agent 端口仅在指定私有地址可达。从独立测试地址核对 Worker、HTTPS、附件与重复投递，保持其他路由不变。[自建邮箱配置](selfhost-mail.md)
2. 分别用授权的 Gmail 和 Outlook 账号检查只读授权、令牌刷新和人工触发的拉取。查看邮件计数、附件与已存 MIME，核对来源已读未随 Hub 阅读变动。Gmail RAW 和 Outlook Graph 的 MIME 表示按各自合同核对。[授权与权限](mail.md#gmail-与-outlook-oauth-只读授权)
3. 在独立恢复目录恢复 Hub，配对原邮件密钥并核对待投对象与邮件备份时点。核对账户、邮件、附件、资料文件和当前快照，确认恢复后的 Hub 使用新世代并拒绝旧会话。旧客户端冻结请求保留供核对。[恢复流程](#一致备份与新路径恢复)
4. 在一核、2 GB 内存、1 GB Swap 目标环境运行实际会使用的日常操作。记录 Hub 和反向代理 的实际内存与总量，记录重开、切页、翻月、勾选、普通保存和各来源同步的结果。把邮件存量、可感知操作时间、实际存储占用和恢复耗时放在同一记录中，供后续决定分页索引、历史检查点及 BLOB 外置。

将隔离验收和真实目标环境的结果按日期记录。公网收件与 HTTPS 投递、真实授权、真实迁移和目标 VPS 资源数据需要单独取得。
