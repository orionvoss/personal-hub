# Gmail、Outlook 与自建邮箱阶段交付

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

2026-11-11 从干净 main `9d3349b08d7ca373190db5bcbea0f4db5f13f1e5` 核对远端，fetch/pull 后在 `feat/mail-gmail-selfhost` 实施。本文分别记录代码、隔离验证、真实账号与生产状态；旧 Graph/cloud-mail 阶段的证据没有用作 Gmail 或自建邮箱的完成证明。

## 实施和验收顺序

1. 核对已有合同、修正仅聚合 Graph/cloud-mail 的旧范围；保留历史验收事实。
2. 并行实现 Gmail 官方 OAuth/API、补齐 Graph、Mox 自建邮箱与原生 Android；主线程集成领域合同、网页和迁移。
3. 用隔离数据库、受控 OAuth/API 与真实 SMTP 协议验证三类来源；覆盖分页、标签、正文/附件、草稿/回复/转发、明确发送与未知结果。
4. 验证真实 Android 模拟器、约390dp布局、返回/键盘/重建及共享恢复；旧 Room 内容不得破坏性迁移。
5. 实测 Hub 和 Mox 总资源、队列重试/永久失败/退信/重启与中继拒绝，核对备份恢复和迁移方案。
6. 审核源码与证据，构建原开发签名 APK，执行完整必要门禁，再提交、合并 main、推送和核对远端。

## 当前矩阵

| 来源 | 代码实现 | 隔离联调 | 真实账号验证 | 生产部署/迁移 |
|---|---|---|---|---|
| Gmail | 官方 OAuth/API、完整分页/history恢复、多标签/线程、正文附件、草稿/回复/回复全部/转发、To/Cc/Bcc、明确发送及远端整理已实现 | 受控官方协议响应、网页与 API 36 原生 App 均通过；系统浏览器授权回 App、刷新失效/撤销/重连、实际附件字节、unknown 恢复通过 | 待本人配置 OAuth 应用并授权 | 未部署真实配置 |
| Outlook | 保留 Graph，补齐变化恢复、身份刷新、正文附件及同等日常闭环 | 本轮 HTTP、网页、原生 App 和授权回链通过；截断发送响应后跨进程保留原 unknown，零新发送 | 待本人配置 OAuth 应用并授权 | 未部署真实配置 |
| 自建域名邮箱 | Mox 直接 SMTP 收发/存储/队列，Hub 单人地址开户/重连、IMAP 同步、网页和原生 App 已实现 | 真正 Mox `serve` 与真实 SMTP 双向协议通过；附件/原件、同域混合投递、451 重试、550 退信、重启续投与中继拒绝通过 | 待本人指定域名及明确测试地址，完成真实外部收发 | 未改真实 MX、未切换或迁移 Cloudflare 邮箱 |

## 合同与权威

已显式升级到 schema 23、全量同步 15、模块同步 2，备份格式 1 保持。迁移 0023 保留旧请求/回执原文和规则 1/2，新增邮件规则 3 支持新来源和断开；缺失线程/Bcc 不改写旧快照。22→23 的升级、回滚和旧 canonical JSON 字节保留经过隔离数据库验证。五 App 同步发布兼容升级，Room 仍为 schema 1；五包原签名从 code 1 覆盖到 code 2 后数据库与 WAL 哈希 5/5 一致。

不完整但可解析的 JSON 写回执不能释放冻结请求；网页与原生 App 均复用完整邮件快照校验。发现旧全量/模块协议会持久关闭写入门禁，重新打开 App 也不会因旧缓存 ready 自动解锁；本机草稿、身份、unknown 保留，兼容基线完成后才能继续。

最终审查还补强了两处边界：备份逐条检查历史/observation，不允许把线程、Bcc、SMTP 阶段先写入再清空以伪装旧 schema，开户声明必须关联存在且范围正确的身份和原始基准；网页重试 unknown 遇到恢复门禁或非 JSON 4xx 时保留原 pending，只有结构化、明确的业务拒绝才能释放。相应构造回归已覆盖失败复现与修正后的行为。

Mox 负责自建邮箱的原始邮件、邮箱状态、直接SMTP投递、持久队列和退信；Hub保留来源副本及本机/服务器草稿与明确操作。已被Mox队列接管的邮件可按SMTP继续重试，Hub unknown不新建另一封自动发送。SMTP网络故障仍可能导致重复投递。

目标 1 核 700 MB 以整套组件新增后的实测为依据，联合资源报告见下文及[性能记录](../performance.md)。入站和出站 TCP 25 可用是设计前提，不是对真实服务器已做网络测试。

## 实际验证与证据

所有数据均为本轮临时库和合成邮件；没有读取已有体验库、真实邮件或 Cloudflare 内容。网页使用隔离的 3391/3393，Android 使用 `PersonalHub_API_36 / emulator-5580`。Google/Microsoft 的响应是受控模拟；Mox 是实际组件，DNS 只把测试域名指向回环 SMTP 接收端。下列原始证据保留在 Git 忽略目录，不上传合成邮件、数据库或密钥。

| 验证 | 结果与证据 |
|---|---|
| 服务端完整门禁 | 最终 `scripts/check-server.sh`：Shell、fmt、全 targets 严格 Clippy、103 单元、177 集成/进程及构建通过；日志 `target/mail-providers/check-server-final.log`。需外部夹具的 6 项手动入口不算默认套件通过项 |
| Gmail/Graph HTTP | 分页、history/delta 失效恢复、标签删除、正文/实际附件、来源草稿、回复转发、To/Cc/Bcc、失效刷新与未知写入不盲重试；包含在当前服务端门禁 |
| 实际 Hosted 集成 | 最终 `target/mail-hosted/hub-acceptance-final.log`（19.48 秒）：占用地址拒绝后换址开户、幂等重放、空密码重连、IMAP 原件附件与状态、三种回复/转发、SMTP 队列观察、DSN 和备份恢复通过；覆盖最终 multipart 发送与严格开户声明校验 |
| 实际 SMTP 与重启 | `target/mail-hosted/smtp-proof/checkpoint.json`、`smtp-resume-evidence.log`：同域 250/451/550 分别完成/延迟/永久失败，实际退信入站；重启后原邮件和相同 queue IDs 保留，解除临时错误后仅调度原队列；DATA 451 后相同队列恢复；匿名中继拒绝 |
| 网页主要闭环 | Gmail 读信/附件/已读/回复全部/来源草稿/To/Cc/Bcc 明确发送/归档；Graph 搜索/正文附件/带附件转发/来源草稿/明确发送；Hosted 真 SMTP 来信与附件/Hub 草稿/带附件转发/三收件人明确发送。各 Send 均通过显式来源同步核对完成 |
| 网页持久恢复 | `node scripts/check-web.mjs` 通过；新增截断 Hosted 开户回执测试保留原冻结请求和本机草稿，完整同请求回执后才释放 |
| Android | 五包构建、36 JVM、六模块 Lint 通过；三来源实际原生 UI、系统授权回链、真实断网/前后台/重建、unknown 跨进程保留；共享恢复最终 12 项通过，其他四 App 回归通过。详见 [Android 证据](../android/mail-providers.md) |

网页附件经真实下载按钮读回并逐字节核对：Gmail 31 B / SHA-256 `4f9924d686e89296e77fa2fb31569f1e94d306a513712e901f25140c8bd9f239`；Graph 41 B / `6ed0b8566de3f07b9acc662bc8463cce1ad25373c9ca2502b5e85c4ea70fc594`；Hosted 39 B / `f19fb839765def400cbee89727260b5ffee5a771b0a2d049beff083cdee7d800`。文件与记录保存在 `target/mail-providers/web/`；Windows Downloads 中本轮生成的三个副本已按摘要核对后清理。

网页截图位于 `target/mail-providers/web/`：`gmail-compose-390.jpg`、`gmail-reading-390.jpg`、`gmail-send-record-390.jpg`、`outlook-forward-390.jpg`、`outlook-send-record-390.jpg`、`hosted-reading-390.jpg`、`hosted-send-record-390.jpg`；Hosted 编辑器另有桌面截图 `hosted-forward-desktop.jpg`。390 CSS px 窄屏读回内容宽 375 px，无水平溢出。Android 关键截图在 `android/verification/screenshots/mail/`，包括 `mail-hosted-created-native.png`、`mail-hosted-forward-editor.png`、`mail-hosted-next-hop-confirmed.png`。

Hosted 网页发送操作 `3ea69b88-6d56-4175-a616-a91c93d90077` 从 accepted 到 `confirmed/smtp_delivered`、版本 5，三位收件人均为受控测试域。这里的完成表示所有下一跳 SMTP 接受，不等于已读或保证进入收件箱。混合失败场景证明：某些人已接收而其他人永久失败时，操作为 `failed/smtp_failed`；不会整封自动重发。

长时间 UI 夹具运行期间再次编译曾替换其可执行文件，3391/3392 退出时的身份保护因而拒绝给出 `CLEANED=1`；保留此非零退出记录，没有放宽进程核验或把它算作通过。随后独立核对专用监听、持有的子进程与临时目录均已回收，未对已有 3000 服务发送信号。

## 自建组件与资源

选择 Mox 以复用成熟 SMTP/IMAP、原件存储、索引与持久队列；生产不引入 Python/Node 常驻依赖。部署、身份、DNS/TLS/发信认证、升级、备份恢复及 Cloudflare 后续迁移见 [自建邮箱指南](../selfhost-mail.md)，模板在 `deploy/mail/`。Cloudflare 原件不存在时不得制造完整 MIME，迁移必须区分可取得的正文、附件和原件并核对来源 ID/摘要。

真实同域混合收件人测试发现 Mox v0.0.17 的单行问题：永久失败分支遗漏该收件人的 SMTP 响应，使 550 错误被按临时失败重试。本轮保留固定上游版本，使用可审阅的 `deploy/mail/mox-v0.0.17-recipient-response.patch` 修复，不能把该构建称为未修改官方发行包。`scripts/mail-build-mox.sh` 校验固定源码和 Go 工具链归档，再构建；两次构建 SHA-256 一致为 `0dc196abf6683d6442293d3c89d68d1ff5369d18313467649a7b8cc083eb5a9a`。上游 `smtpclient` 与 `queue` 测试、真实 250/451/550 和重启续投均通过。构建清单为 `target/mail-hosted/patched-build/BUILD-MANIFEST.txt`。

联合资源实际完成：同一 transient cgroup 固定 CPU 0、CPU 配额 100%、MemoryMax 600,000,000 B（内核读回 599,998,464 B）、swap 0；包含 Hub、Mox 父子进程与索引/队列、Caddy 真实 TLS、受控 DNS/SMTP 和测试驱动。43 封 Graph、5 封 Gmail、三来源并发同步、十份不同的 2 MiB 附件、实际 SMTP 外发/Sent 副本及 HTTPS 大于 25 MiB 的 MIME 原件均通过字节摘要核对。整组内存峰值 **357,904,384 B（约 341.3 MiB）**，high/max/oom/oom_kill 计数为 0，24.45 秒完成并回收。

首轮资源测试没有 OOM，但实际大附件发送遇到 Mox urlencoded 表单的 10 MiB 上限，不能算通过。Hosted 适配器现使用 Mox 官方 multipart 文件 part，直接传真实附件字节并减少 Base64 复制；修正后的同一最大负载通过。两轮证据分别保存在 `target/mail-hosted/resource-600mb-1/`、`resource-600mb-2/`，详细限制、进程 RSS、磁盘和局限见[性能记录](../performance.md)。这是明确样本的应用组测量，仍需为整机操作系统保留余量；不承诺任意邮箱大小、长期历史或真实网络下的容量/时延。

## Android 安装包

五包均为原开发签名的 `0.2.0-dev / versionCode 2`，minSdk 29、targetSdk 36；邮件 `applicationId=dev.personalhub.mail`，仍是开发调试版，Room 没有破坏性迁移。邮件包大小 29,920,707 B：

```text
\\wsl$\Project\root\Project\android\artifacts\0.2.0-dev\personal-hub-mail-0.2.0-dev.apk
SHA-256 b09bcd1ec2e69cf284c5ad3cb0343b3446b7630726cc1e7c35ab0c2c35855e80
```

其余四包、`manifest.json`、`SHA256SUMS.txt` 在同一目录。全部 APK、截图、原始日志与本地证据均不纳入 Git。

## 真实配置边界

真实账号与外部收发需本人参与，只在全部可独立工作完成后集中给出最少配置步骤；不向聊天索取密码、token或私钥。真实测试只发送到本人明确指定地址。DNS/TLS/MX/PTR/SPF/DKIM/DMARC提供模板，不自动修改；保留Cloudflare旧邮箱及真实邮件。

本人后续只需在自己的受保护配置中完成 [Gmail/Outlook OAuth 应用设置](../mail-oauth.md)，从网页或 App 点授权并在官方页面登录；按 [自建邮箱部署说明](../selfhost-mail.md) 填入自己的域名、服务器主机名、DNS/TLS 参数，最后明确受控测试收发地址。聊天不接收密码、token 或私钥。真实授权/外部投递、API 29 实机及生产上线仍未验证；现有 Cloudflare 服务保持原状。
