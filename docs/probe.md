# 探针模块（Multi-VPS 服务器监控与网络质量）

「探针」是 Personal Hub 第六个内置核心模块（入口 `/probe`），用于个人私有管理多台 Debian 13 Linux x86_64 VPS，不提供公开状态站、Android 客户端、告警推送、远程终端或任意命令/URL 执行。

## 架构与数据隔离

- **主服务器（Personal Hub）**：内置 `src/modules/probe/` 管理面板与本机采集器（复用 `probe-core`，无需重复安装 Agent）。所有探针数据保存在独立的 **`probe.sqlite3`** 中，不进入五业务模块的设备同步游标与业务备份流。
- **远程 VPS（`personal-hub-agent`）**：单可执行文件、单线程 Tokio 运行时，无公网监听端口，仅主动通过 HTTPS 向主服务器上报数据与轮询预定义任务。
- **凭据隔离**：首次接入使用 24 小时一次性注册令牌（`phubr_`），注册后换取独立设备凭据（`phubp.`），服务端仅存储 SHA-256 摘要。第三方 IP 数据源 API Key 仅存储在主服务器，使用独立 `.probe.key`（0600，AES-256-GCM）加密，绝不下发给远程 Agent，网页不回显完整密钥。

## 默认低频采集频率

| 采集项 | 默认间隔 | 说明 |
|---|---|---|
| CPU / 内存 / Swap / 系统负载 | 2 分钟 | 使用 `/proc/stat`、`MemAvailable`（剔除可回收缓存） |
| 网络流量累计 | 2 分钟 | 按网卡排除回环与常见虚拟网卡，计算周期平均速率 |
| Agent 状态上报 | 2 分钟 | 断联期间保留有限离线队列（最多 256 项 / 2 MiB） |
| 磁盘容量和使用率 | 15 分钟 | `/proc/mounts` + `statvfs`，过滤伪文件系统 |
| 三网延迟 / 丢包 / 抖动 | 15 分钟 | 电信、联通、移动（北京/上海/广东），非 root TCPing，每目标默认 20 包 |
| 公网 IP 变化检查 | 1 小时 | IPv4、IPv6 分离检测，变化后使旧 IP 快照失效并重查 |
| 互联网服务可用性及地区 | 12 小时 | 17 项受控服务（不含 Steam），区分可访问/部分/地区不支持/失败/无法确认 |
| IP 风险评分与信誉 | 24 小时 | 主服务器执行，保留各数据库原始分与风险因子，不平均合并 |
| IP 基础属性 | 7 天 | 含纯 Rust RFC 1035 PTR 反向解析 |
| 静态 OS / 硬件信息 | 启动时 | 内核、架构、虚拟化、CPU 型号、核数、boot_id |
| 带宽测速 | 仅手动 | Cloudflare 公共测速，严格遵守总超时与传输上限（35 / 70 MiB，末块精确截断），禁止同服务器并行重复测速 |

## 数据保留、备份、故障隔离与恢复

- 2 分钟原始指标：7 天；15 分钟汇总：30 天；1 小时汇总：1 年（图表按全时间范围分桶聚合，绝不截断最新数据）。
- 三网测量原始记录：90 天；每日汇总与每日流量：长期；服务检测：90 天；IP 属性与风险变更记录：长期。
- 故障隔离：若 `probe.sqlite3` 损坏或无法打开，Personal Hub 会明确记录错误日志并将探针路由降级为 `503 probe_db_unavailable`，**其余五个业务模块照常启动运行**。若 `.probe.key` 异常或与库内密文不匹配，探针面板与免 Key 数据源仍继续工作，仅加密保存/解密第三方 API Key 降级提示。
- **重要：成对备份与迁移 `probe.sqlite3` 与 `.probe.key`**：`probe-backup` 仅备份 SQLite 数据，**不包含 `.probe.key`**（默认位于 `probe.sqlite3` 同目录，或 `PERSONAL_HUB_PROBE_KEY_FILE` 指定路径）。迁移或恢复时必须将原 `.probe.key` 一并保留（权限 `0600`，属主为 Hub 服务用户，切勿输出文件内容）；若 `.probe.key` 确实遗失，所有服务器档案、流量、费用与历史仍可正常恢复，仅需在「探针设置」重新保存第三方 IP API Key。
- 备份、恢复与清理（不干扰主业务库）：

```sh
/srv/personal-hub/bin/personal-hubctl probe-backup
/srv/personal-hub/bin/personal-hubctl probe-restore /path/to/backup.sqlite3 /path/to/new-probe.sqlite3
/srv/personal-hub/bin/personal-hubctl probe-prune 90
```

## 统计口径与限制

1. **三网网络质量**：由目标 VPS 主动向国内各运营商观测点发起（非国内观测节点单向回测），采用非 root TCPing 端口连接探测。表中比例为**按有效探测包加权的 TCP 连接失败率（不等同于 ICMP 真实网络丢包率）**；明确区分 `连接成功`、`连接超时`、`目标拒绝连接`、`协议/地址族不支持`、`连接异常` 与 `无有效样本`，不可测样本不作为 100% 丢包计入运营商均值；首页卡片与明细仅使用严格同轮次 `MAX(ts)` 数据。
2. **服务可用性**：不登录真实账号、不测付费内容、不规避验证码或地区限制。ChatGPT 联合校验 OpenAI API 未授权地区响应与 Web 入口，仅 Cloudflare `/cdn-cgi/trace` 返回 `loc=` 时诚实标为「无法确认」（不补造平台地区）；无登录态仅入口可达的 AI/社交服务标为「部分/入口可达」。仅在平台响应明确返回地区码时展示地区，绝不用 IP 地理位置代替。
3. **IP 风险评分**：各数据源评分模型不同，面板按数据库分别展示原始分与状态（`ok` / `not_configured` / `quota_exceeded` / `failed` / `unsupported`）。免 Key 源：`ipapi.is`（可选 Key 提升额度）、`ipwho.is`、`IP2Location.io`（可选 Key）、`DB-IP`、`IPinfo`（可选 Token）；需免费 API Key：`AbuseIPDB`、`ipregistry`、`IPQualityScore`、`Scamalytics`（`用户名:密钥`）。
4. **费用管理**：采用定点整数（精度 0.0001）存储与汇总，多币种独立统计，仅用于展示，不自动续费、不自动产生记账流水。

## 发布、升级与 Agent 部署

主程序沿用 `personal-hub-<标签>.tar.gz` 与 `personal-hub-linux-x86_64.sha256`；Agent 使用独立 `personal-hub-agent-<标签>.tar.gz` 与 `personal-hub-agent-linux-x86_64.sha256`。

- **主服务器升级**：`update-personal-hub`（升级时若存在 `probe.sqlite3`，自动在 `backups/` 生成升级前探针备份）。
- **Agent 首次安装（Debian 13 systemd，最小权限普通用户 `personal-hub-agent`）**：
  - 安装器创建 `personal-hub-agent:personal-hub-agent` 属主、`0700` 权限的 `/etc/personal-hub-agent` 与 `/var/lib/personal-hub-agent`；注册时先验证配置目录可写并预建 `0600` 临时文件，再消耗一次性令牌；注册完成后 systemd 运行期通过 `ProtectSystem=strict` 仅开放 `/var/lib/personal-hub-agent` 可写，配置目录保持只读。
  - 令牌通过静默交互输入或 `0600` 临时文件经 stdin 传入，**不写入 shell 历史或命令参数**。

```sh
# 先在网页「探针 → 添加服务器」取得一次性令牌并写入权限为 0600 的临时文件
install -m 600 /dev/null /tmp/phub-enroll.tok
printf '粘贴一次性注册令牌并回车: '; IFS= read -rs PHUB_TOKEN; printf '\n'
printf '%s' "$PHUB_TOKEN" > /tmp/phub-enroll.tok; unset PHUB_TOKEN
# 安装脚本会校验 SHA-256、创建专用用户、校验目录/配置权限、注册并启动 systemd 服务
./install-agent.sh --from-github --systemd \
  --server https://你的域名 \
  --server-id 服务器ID \
  --token-file /tmp/phub-enroll.tok
rm -f /tmp/phub-enroll.tok
```

- **Agent 独立升级**：`./upgrade-agent.sh --from-github --systemd`（保留 `/etc/personal-hub-agent/agent.json` 与离线队列；若新版启动失败自动回退旧二进制）。
- **Agent 卸载**：`./uninstall-agent.sh`（加 `--purge` 同时删除配置、队列与专用用户）。
- **状态与日志**：`systemctl status personal-hub-agent`、`journalctl -u personal-hub-agent -n 50`。
- **升级失败保护与回退**：主程序升级脚本仅在备份及校验通过后切换 `current` 并保留旧版本目录与 `pre-upgrade-probe-*.sqlite3` 备份；如需恢复探针库，停止主服务后使用 `probe-restore` 恢复到新路径。
