# 探针模块（Multi-VPS 服务器监控与网络质量）

探针入口 /probe，用于个人私有管理多台 Debian 13 Linux x86_64 VPS，不提供公开状态站、告警推送、远程终端或任意命令执行。

## 工作台操作

在总览筛选、排序或打开节点后，可查看概览、网络质量、流量、服务检测和信息。顶栏刷新当前视图，切换工作台时区会更新读数和图表。费用和月流量在节点编辑中配置，采集间隔、观测点、检测服务与历史清理在设置中管理。

探针共用工作台会话，在线请求不进离线写队列。按需任务以 15 秒长轮询追踪，最长等待 180 秒。离开视图会停止本地追踪，需要终止服务端任务时使用取消按钮。测速须确认流量消耗。接入命令和手动令牌仅在凭据弹窗中显示，关闭即清空。

## 架构与数据隔离

- **主服务器（Personal Hub）**：内置 `src/modules/probe/`（按职责拆分为 `storage.rs`、`ingest.rs`、`ip_quality/`、`runtime/`、`http/`、`queries/`）管理面板与本机采集器，复用 `probe-core/`（含 `services/{mod,rules}.rs`）与核心 `SqliteWorker`。所有探针数据保存在独立的 **`probe.sqlite3`** 中（打开时校验 `application_id`、迁移版本与必需表/列结构，不做日常全库完整性扫描），不进入四业务模块的设备同步游标与业务备份流。
- **远程 VPS（`personal-hub-agent`）**：单可执行文件、单线程 Tokio 运行时，无公网监听端口，主动通过 WireGuard 内网 HTTP 或独立 HTTPS 入口向主服务器上报数据与轮询预定义任务。HTTP 传输与状态机分离于 `agent/src/transport.rs` 和 `runner.rs`；离线队列 `spool.rs` 采用单次序列化、按项计数淘汰及 `O_NOFOLLOW | O_CLOEXEC` 原子替换写入。
- 注册双方核对协议版本 1。发布构建通过环境变量 PHUB_RELEASE_VERSION 注入标签。上报按完整 JSON 字节数分批，400 或 413 拆批重试，单条仍被拒时写到独立的 .dead.json 队列（最多 256 项或 2 MiB），后续继续发送。401 等待 60 秒后重试。
- **请求体上限**：两种 Agent 入口都按接口独立限制请求体（注册 `16 KiB`、上报 `512 KiB`、拉取任务 `1 KiB`），不复用主站 `32 MiB` 限制。
- **凭据隔离**：首次接入使用 10 分钟安装凭证（`phubi_`）或备用的 24 小时手动注册令牌（`phubr_`），注册后换取独立设备凭据（`phubp.`），服务端仅存储 SHA-256 摘要。当前版本移除了风险查询配置，升级时请先更新独立 Agent，再更新 Hub，避免旧 Agent 解析新配置失败。
- **参数校验与工作台时区**：`sort_order`、`traffic_reset_day`、`traffic_quota_gb`、`offline_timeout_secs`、`older_than_days` 及查询参数严格校验范围和格式，拒绝非法输入而非静默截断回退。探针与主站共享工作台时区，配置读取失败时显式报错，不擅自回退为 `Asia/Hong_Kong`。

## 默认低频采集频率

| 采集项 | 默认间隔 | 说明 |
|---|---|---|
| CPU / 内存 / Swap / 系统负载 | 2 分钟 | 使用 `/proc/stat`、`MemAvailable`（剔除可回收缓存） |
| 网络流量累计 | 2 分钟 | 按网卡排除回环与常见虚拟网卡，计算周期平均速率 |
| Agent 状态上报 | 2 分钟 | 断联期间保留有限离线队列（最多 256 项 / 2 MiB） |
| 磁盘容量和使用率 | 15 分钟 | `/proc/mounts` + `statvfs`，过滤伪文件系统 |
| 三网延迟 / 丢包 / 抖动 | 15 分钟 | 电信、联通、移动（北京/上海/广东），非 root TCPing，每目标默认 20 包 |
| 公网 IP 变化检查 | 1 小时 | IPv4、IPv6 分离检测，变化后使旧 IP 快照失效，后台按计划更新属性 |
| 互联网服务可用性及地区 | 12 小时 | 16 项受控服务，区分可访问/部分/地区不支持/失败/无法确认 |
| IP 基础属性 | 7 天 | 含纯 Rust RFC 1035 PTR 反向解析 |
| 静态 OS / 硬件信息 | 启动时 | 内核、架构、虚拟化、CPU 型号、核数、boot_id |
| 带宽测速 | 仅手动 | Cloudflare 公共测速，严格遵守总超时与传输上限（35 / 70 MiB，末块精确截断），禁止同服务器并行重复测速 |

## 数据保留、备份、故障隔离与恢复

- 2 分钟原始指标：7 天；15 分钟汇总：30 天；1 小时汇总：1 年（图表按全时间范围分桶聚合，绝不截断最新数据）。
- 三网测量原始记录：90 天；每日流量：长期；服务检测：90 天；IP 属性变更记录：长期。
- 故障隔离：若 `probe.sqlite3` 损坏或无法打开，Personal Hub 会明确记录错误日志并将探针路由降级为 `503 probe_db_unavailable`，**其余四个业务模块照常启动运行**。旧库中已有的凭据、快照与旧密钥文件保留，服务不再读取第三方密钥。
- 备份、恢复与清理（不干扰主业务库）：

```sh
/srv/personal-hub/bin/personal-hubctl probe-backup
/srv/personal-hub/bin/personal-hubctl probe-restore /path/to/backup.sqlite3 /path/to/new-probe.sqlite3
/srv/personal-hub/bin/personal-hubctl probe-prune 90
```

## 统计口径与限制

1. **三网网络质量**：由目标 VPS 主动向国内各运营商观测点发起（非国内观测节点单向回测），采用非 root TCPing 端口连接探测。表中比例为**按有效探测包加权的 TCP 连接失败率（不等同于 ICMP 真实网络丢包率）**；明确区分 `连接成功`、`连接超时`、`目标拒绝连接`、`协议/地址族不支持`、`连接异常` 与 `无有效样本`，每个测点在每轮至少成功一次才参与综合统计，部分失败按实际请求数加权，全部不可用时综合失败率为空。单点原始记录保留，单点超时不能证明整条运营商线路故障；首页按时间顺序展示最近 30 个实际轮次，每轮按接收包数对有效目标的延迟取加权中位数。右侧延迟和排序只用最新轮，缺测的运营商留空。悬停、轻触或用左右键查看时间及 TCP 连接失败率。
2. **服务可用性**：不登录真实账号、不测付费内容、不规避验证码或地区限制。ChatGPT 联合校验 OpenAI API 未授权地区响应与 Web 入口，仅 Cloudflare `/cdn-cgi/trace` 返回 `loc=` 时诚实标为「无法确认」（不补造平台地区）；无登录态仅入口可达的 AI/社交服务标为「部分/入口可达」。仅在平台响应明确返回地区码时展示地区，绝不用 IP 地理位置代替。
3. **网络属性**与 16 项服务检测共用地址族选择。主服务查询 [ipapi.is 匿名接口](https://ipapi.is/free-tier.html)、[ipwho.is](https://ipwhois.io/documentation) 和 PTR，合并有值的字段。可分别查询公网地址、刷新当前地址族属性或重测单项服务。

上海 IPv4 电信与移动采用 [FindPing 上海目录](https://www.findping.com/ip-data/isp-probes) 的固定候选地址 `101.226.101.195:443`、`117.185.117.109:80`，保留 2500 毫秒超时。配置仍使用 `ct-sh`、`cm-sh`，新样本 ID 加 `-v2`。无后缀的历史样本分别对应 `101.226.94.124:80`、`117.185.253.224:80`。Hub 本机与远程 Agent 共用测点定义，Hub 按采集时间和上报 ID 保存原样本。升级 Hub 不会替换远端 Agent，旧版采集或离线补报仍可能带原 ID。原 ID 仅保留在原始记录中，不纳入首页、趋势或峰谷。最新轮按启用配置匹配当前样本 ID，缺测显示“等待采集”。境外可达性需以更新后各节点的实测为准。

首页和网络质量默认优先 IPv4。双栈节点可在网络质量页切换到 IPv6，各协议独立统计。全局设置仍控制启用哪些测点。采集端每轮按本机接口和内核选路判断 IPv6 能力，明确未配置时跳过 IPv6 测点和服务检测，恢复后按原计划重新检测。已有 IPv6 地址但连接异常时保留异常状态。网页根据最近一次公网地址上报显示可用协议，可手动查询公网 IP 更新。

4. **服务器记录**只保留付款周期、单价及其币种、到期日。金额精度为 0.0001，按原币原周期保存。探针库版本 3 支持空库初始化和从版本 2 事务升级。升级移除未使用的网络质量日汇总和废弃节点字段，保留版本 2 的统一单价、备注与每日流量。更早版本需先用支持版本 2 的程序升级。记账由用户自行录入。

## 查看与手动检测

网页进入时读取已有数据。停留、切回窗口不会自动刷新，工具栏刷新只读当前视图。最近联系来自上报或心跳，普通取任务不更新时间。服务使用各自的检测时间。网页关闭不改变后台采集、心跳、离线判定与补传。

手动提交后，本机资源采集直接返回最新结果；其余任务和 网络属性查询通过事件等待（长轮询）及时获取完成或失败状态，不再固定等待 4 秒后才首次查询。退出、换服务器或离开标签即停止跟踪，后台任务继续。远程 Agent 保持低频后台采集，空闲时通过长轮询即时接收手动任务并在完成后立即上报。网络质量页与进行中的提示支持取消任务。独立的 网络属性查询只读取已启动或执行中地址族的新快照。带宽测速需要另外确认目标及流量。

主机和远程 Agent 共用地址检测。Linux 全局单播地址来自 /proc/net/if_inet6，排除暂定、重复地址检测失败和弃用地址。内核选择到既有 Cloudflare 目标的源地址，UDP 选路本身不发包，也不能证明 HTTPS 可达。公网查询与服务检测均直接连接，限定 DNS 和源地址族，保留 TLS 验证。公网 IP 来自外部响应，不从前缀或本机网卡推断。查询失败时按 ipify、Cloudflare 顺序记录错误，如 dns_no_aaaa、no_route、certificate、timeout。上次成功地址会注明，单个服务失败不影响地址族判断。

需要定位真实网络时，可在目标 VPS 按需只读检查已有目标：

```sh
ip -6 address show scope global
ip -6 route get 2606:4700:4700::1111
getent ahostsv6 api64.ipify.org
curl -q -6 --noproxy '*' --max-time 5 https://api64.ipify.org
```

## 发布、升级与 Agent 部署

主程序沿用 `personal-hub-<标签>.tar.gz` 与 `personal-hub-linux-x86_64.sha256`；Agent 使用独立 `personal-hub-agent-<标签>.tar.gz` 与 `personal-hub-agent-linux-x86_64.sha256`。

- **主服务器升级**：`update-personal-hub`（升级时若存在 `probe.sqlite3`，自动在 `backups/` 生成升级前探针备份）。
- **首次安装**前，在 Hub 将 `PERSONAL_HUB_AGENT_ORIGIN` 设为 [WireGuard 内网地址](deployment.md#wireguard-内网-agent)（如 `http://192.168.90.1:3001`）或独立公网 HTTPS 源（如 `https://agent.example.com`）。内网 HTTP 只接受 RFC1918 私有 IPv4，注册、上报和任务轮询均绕过系统代理。地址不能含凭据、路径、查询或片段。缺失、无效或与主站相同均不生成命令，不从请求头推断。在探针中添加目标服务器，保存后点「复制安装命令」，在目标 Debian 13 x86_64 的 root Bash 中一次粘贴执行。命令从官方 Release 清单锁定版本，HTTPS 下载后校验外层 SHA-256、包内 SHA256SUMS 与版本，再使用包内安装器。精简系统需具备 curl、ca-certificates、tar、gzip、coreutils、util-linux、passwd、grep 和 systemd。
- 一次安装凭证限该服务器，10 分钟有效，经标准输入传递。剪贴板或终端历史可能保留敏感内容，请勿分享。备用手动方式可在已验证的解包目录使用 `scripts/install-agent.sh --systemd --server Agent通信地址 --server-id 服务器ID --token-file 私有文件路径`，令牌文件需 0600，使用后及时清理。重新生成、撤销或任一方式注册成功均使两份旧凭证失效。
- 安装器创建专用普通用户 personal-hub-agent，配置和状态目录均为 0700，agent.json 为 0600，保存独立通信地址、服务器标识和注册凭据。安装后核对服务已启用且 active，回到网页手动刷新。已注册时拒绝覆盖配置及离线队列。如注册成功但启动失败，请检查日志，修复后执行 `systemctl enable --now personal-hub-agent.service`。确需重绑时先核对目标和离线队列，再撤销旧凭据。
- 升级 Hub 会保留检测周期与其余服务选择、更新受影响的配置版本并取消已移除服务的旧待执行任务。
- **Agent 独立升级**时，在目标 VPS 的 root 终端执行 `update-personal-hub-agent`。安装器已将升级脚本放在 `/usr/local/libexec/personal-hub-agent/upgrade-agent.sh`。命令从 GitHub Latest Release 获取并校验 Agent，保留 systemd 服务、`/etc/personal-hub-agent/agent.json` 中的注册身份和 Agent 通信地址，以及离线队列 `/var/lib/personal-hub-agent/spool.json`。新版启动失败时自动恢复旧二进制。
- **已有节点切换到内网**时，先升级到支持内网 HTTP 的 Agent 版本。切换 Hub 入口后，停止各节点的 Agent，仅修改其 `agent.json` 中的 `server_url`，保留机器凭据、权限和离线队列，重新启动并核对上报。无需重新注册。安装与升级包仍从 GitHub 经 HTTPS 下载。
- **Agent 卸载**：`./uninstall-agent.sh`（加 `--purge` 同时删除配置、队列与专用用户）。
- **状态与日志**：`systemctl status personal-hub-agent`、`journalctl -u personal-hub-agent -n 50`。
- **升级失败保护与回退**：主程序升级脚本仅在备份及校验通过后切换 `current` 并保留旧版本目录与 `pre-upgrade-probe-*.sqlite3` 备份；如需恢复探针库，停止主服务后使用 `probe-restore` 恢复到新路径。开发工具链由根目录 `rust-toolchain.toml` 固定为 `stable`（含 `rustfmt`、`clippy`），CI 按改动范围检查。
