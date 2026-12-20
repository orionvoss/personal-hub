# 开发与验证

当前源码和持久边界见[架构](02-architecture.md)，启动及 API 见[运行指南](operations.md)，交付流程见[Git 工作流](10-git-workflow.md)。认证、同步和 MCP 合同分别维护在[认证与冲突](26-owner-access-sync-design.md)和[MCP 使用](mcp.md)，资源测量口径见[性能与资源](performance.md)。历史各阶段交付报告和早期验收成绩已归档在 Git 标签 `archive/milestone-reports-2026-11`。

当前运行合同为 **schema 26、全量同步协议 16、模块同步合同 3、冲突 API 1、备份格式 1**。MCP 有 81 个工具，只读配置发现 36 个。开发验收使用隔离协议对端、临时库、模拟身份和自建内容。

正式模块名称为 **日程、记账、资料、邮件、密码库**，技术目录及测试前缀沿用 `time`、`finance`。项目／时期与子任务属于日程的既定内置范围；日程模块整体尚未完成，当前需求与边界见[产品范围](01-product-scope.md)。

## 正式验收

最新完整门禁（2026-11-11 服务端稳定性审计后）通过 `scripts/check-server.sh`：Shell 语法检查、`cargo fmt --check`、全目标严格 Clippy（`-D warnings`）、**110 项单元测试**、**185 项集成／进程测试**及正常构建；6 项需外部夹具或资源隔离的手动测试按设计忽略。真实账号 OAuth、外部 SMTP 投递、最低 API 29 设备验证与正式生产部署尚未执行。

构建注意：当前锁定的 `imap-proto 0.10.2` 在 Rust 1.99.1 下编译与测试通过，但 Cargo 会提示其代码将在未来 Rust 版本不兼容；后续升级工具链时须复核上游修复或替代版本。

Windows PowerShell 中的完整开发验收入口：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

该入口按顺序执行仓库全部 Shell 脚本语法检查（覆盖 `deploy/common.sh`、`scripts/*.sh`（含 `bootstrap-agent.sh` 内层脚本）、`scripts/personal-hubctl`、`scripts/update-personal-hub` 与 `tests/device_sync/probe-install.sh`）、`fmt --check`、全目标严格 `clippy --workspace --all-targets --locked -D warnings`、构建与 `cargo test --workspace --locked`。真实进程的配置、启动、重启、退出、迁移、健康及静态资源回归已归入 `tests/device_sync/core/{startup,assets}.rs`；全新安装、备份恢复与升级在 `core/install.rs` 中由 `cargo test` 一次执行。当前完整验收不依赖 Python 或 Node；Rust 资源场景核对全部静态文件、同源安全响应头和原生模块引用图，新增网页行为另在真实浏览器验证。

工具链由根目录 `rust-toolchain.toml` 统一固定为 `stable`（含 `rustfmt`、`clippy`）。GitHub Actions 在 `.github/workflows/ci.yml` 按改动路径轻量分流（纯文档改动跳过编译，Shell/Web/探针/主站各自运行最小必要检查且不做 `--release` 构建）；正式 Linux Release 仍由手动触发的 `.github/workflows/publish-linux-release.yml` 负责。

有范围明确的变更时，先运行受影响场景：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked finance
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked bills
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync core::
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync time::calendar
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync time::todos::planning
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync mcp:: -- --nocapture
~~~

`tests/device_sync.rs` 只登记模块；`tests/device_sync/{time,finance,mail}/` 及 `material.rs`、`vault.rs` 与五个业务领域对应，`core/` 放公共能力，`mcp/` 放适配集成。`tests/support/` 管理私有目录与模拟设备、受控进程、curl 请求、完整分页终端、SQL 快照、备份及显式旧 schema 夹具；测试支持不依赖生产内部私有模块，也不向生产添加故障或改时入口。

| 场景位置（tests/device_sync/） | 覆盖 |
|---|---|
| mcp/{mod,account,domains,finance,recovery,time}.rs | 官方 rmcp 真实 stdio、两版生命周期、当前工具发现及实际 outputSchema、首次登录互斥、旧配置拒绝与有效新身份无法套用旧日志、四个冲突工具、未知结果撤销及重登恢复、原业务与字节分页/故障/基线、真实 TLS 登录及写入、证书和主机名失败 |
| core/identity_sync.rs | 模拟会话/撤销、record 门禁、幂等、分页/确认、竞争、SQL 回滚与新进程重放 |
| core/module_sync.rs | 五模块独立接入、模块范围分页/ACK、跨页基线与恢复隔离 |
| material.rs | 三类资料 CRUD、实际文件、组合搜索、字节预算分页、版本冲突、schema 19 升级及历史文件备份／损坏拒绝 |
| core/install.rs | 私有前缀全新安装、初始化／启动／登录、实际备份恢复、停机升级与配置密钥保留 |
| core/search.rs、mcp/domains.rs | 六类原权威只读搜索／引用；资料/邮件/密码库真实 SDK 输出 Schema、长正文、手动候选与收据 |
| core/owner_access.rs | 真实 CLI 生成密钥、Cookie/CSRF/同源、独立上下文、退出/到期、持久限速/轮换/撤销、schema 13 转换及原收据、严格旧备份与恢复 |
| core/reconciliation.rs | 两个持久模拟端离线和在线独立增量、五类型/五记账 kind、同对象手动候选、文本及删除竞争、决定重启与第三次修改、SQL 整体回滚、备份中的候选及决定损坏拒绝 |
| core/backup_{baselines,io}.rs | 恢复身份/完整基线、已提交 WAL、一致快照、文件发布、真实 I/O/锁失败、旧 schema |
| core/{startup,assets}.rs | 默认/显式配置、路径与退出、真实迁移、停机排空及上传准入；遍历全部 web 资源，验证内容/MIME/CSP/安全头/缓存和原生导入图 |
| mail/{mod,providers,gmail,hosted,hosted_resources}.rs | Graph/Gmail 只读协议、OAuth/PKCE、分页、退役入口拒绝和隔离 Mox 收件及恢复 |
| vault.rs | 密文头/条目、AES-GCM 密文与加密头重包历史和密文备份恢复；仅模拟秘密 |
| time/projects.rs、time/todo_series.rs | 项目/时期与子任务日期/归属/循环/冲突/schema 15 与备份恢复；重复待办生命周期、物化/跳过/结束及历史恢复 |
| time/todos/{mod,recovery,execution,deadlines,planning}.rs | 待办权威、严格门禁、版本/幂等/删除、多执行时段、截止/计划筛选与冲突、SQL 回滚、10×8 keep-alive 排空、新进程、schema 4 与恢复 |
| time/events.rs、time/{recurrence,recurrence_recovery}.rs | 单次/重复的生命周期、时间边界、查询、门禁/限额、并发回滚、WAL 快照与严格损坏拒绝 |
| time/calendar.rs | 类别/关键词与有效实例、先过滤后限额、系列 seek 与例外、显式恢复竞争/回滚、WAL/完整基线 |
| finance/{entries,recovery}.rs | 八位金额、八币种、交易/调整/预算、引用/日期/日末溢出、筛选/完整汇总/读取基准、竞争/重放/回滚、旧 schema 与严格损坏拒绝 |
| finance/{bills,bills_recovery}.rs | 月末/身份/下月编辑/生命周期、精确确认、版本/重放、三处回滚、长期待处理/分页、schema 11、WAL/跨页关联基线和损坏拒绝 |

## 测试责任与删减依据

按可观察行为和独立失败条件划分测试层级：纯解析与计算边界放在单元测试；配置生效、HTTP、持久化、迁移升级与重启放在真实进程测试。不同领域的事务、旧收据和恢复场景即使结构相近，也验证各自的权威与历史，不能仅因代码相似而删去。

测试只创建私有临时数据库、模拟凭据和受控进程；curl 显式 `--noproxy '*'`，凭据从临时文件读入，不在日志记录正文或认证头。停止前核对 PID、可执行文件及精确数据库路径。默认地址测试要求 3000 端口空闲；遇到占用先调查，不停止其他服务。10 轮 × 每轮 8 个认证 keep-alive 的停机退出/重启回归保留在 `time/todos/deadlines.rs`。

## 脚本用途审计

| 路径 | 调用关系与保留理由 |
|---|---|
| scripts/check-server.sh | 唯一完整验收入口；编排唯一质量门禁；进程及资源测试在 core/，继续复用 support |
| scripts/dev-env.sh | 所有 WSL 开发入口使用，仅向子进程补现有 PATH/代理默认值 |
| scripts/calendar-browser-fixture.sh | 正常二进制、私有库和模拟访问密钥。使用 util-linux 的 script 在伪终端生成模拟密钥。退出前核对可执行 inode 和精确 DB 路径 |
| scripts/ui-browser-fixture.sh | UI 工作区隔离浏览器入口；复用正常服务、私有数据库及现有 Rust 邮件协议对端，提供模拟邮件和独立访问密钥；退出由自有停止文件协调清理 |
| examples/resource-baseline/ | 当前可选 Rust 资源测量：私有库、单 CPU、正式 HTTP、逐页落盘及 ACK；包含未计时的响应真实性核对，方法和实测见 performance.md |
| scripts/performance-baseline.sh | 可选 release 构建/运行入口；必要时用现有 uv 准备临时 Python |
| scripts/performance-baseline.py | 上一入口的实际数据生成、HTTP/CLI/并发计时及清理；Python 标准库 |
| scripts/performance-query-plan.rs | Python 用 rustc 链接同版本 bundled SQLite，取得真实查询计划；非第二套性能入口 |
| scripts/performance-browser-probe.js | 仅供隔离页 DevTools，点击到完成状态后双 rAF；正式页面不引用，stop 后移除 |
| scripts/check-environment.sh | 独立工具链/代理/依赖下载诊断，使用临时 Cargo 缓存；不是应用验收重复项 |

性能 Rust 辅助程序与浏览器探针测量对象不同，环境检查使用空缓存验证依赖下载，不并入日常验收。清理脚本前同时检查源码调用和本表的手工入口，不能把未被 `check-server.sh` 调用视为无用。

## 原生前端维护

`web/time/`、`web/finance/`、`web/material/`、`web/mail/`、`web/vault/` 是五个领域主目录，页面/样式和功能实现集中于各自目录；通用浏览器能力在 `web/shared/`。根目录两个 `*.js` 只启动 `page.js`；`finance-snapshot.js` 保留原 URL 的显式导出。无包管理清单、前端构建系统或运行时依赖；修改内置资源后须正常 `cargo build` 并重启隔离夹具再重新加载浏览器（服务不从磁盘热读 `web/`）。

各领域的 `session.js` 拥有连接、编辑票据和界面锁，业务和冲突写入都走 `commit`/`sendPending`。`shared/access.js` 管理 Cookie 登录、每页独立 IndexedDB 与 Web Locks；`shared/requests.js` 统一请求发送、回执分类及持久槽更新；`shared/sync.js` 按整页验证、持久保存、确认顺序恢复。新增领域资源只登记对应领域 Rust `page.rs` 的 `ASSETS`；首页与公共资源分别登记 `app/assets.rs`、`core/http/assets.rs`，`app/assets.rs` 为路由与离线 manifest 共用组装入口。`core/assets` 测试遍历 `web` 文件与 import，验证 MIME、安全头及缓存。

UI 使用锁定版本的 `web/shared/basecoat-1.1.0.min.css`、共享 `workspace.css` 和原生 `shell.js`，CSS 加载顺序为 Basecoat → 共享工作区 → 领域布局；颜色使用共享设计变量。Basecoat 许可在 `licenses/basecoat-1.1.0.txt`，升级须同步核对上游版本、许可、CSP 兼容及资源大小。

日常快捷入口与偏好在 `time/todos/quick.js`、`time/preferences.js`、`finance/entry-defaults.js`、`mail/message-order.js` 和 `shared/preferences.js`：待办快捷动作须携带查看版本并保留完整计划／关系，重复发生项保持稳定身份，记账默认值须检查账户有效性并清空金额／备注，页面加载与偏好恢复不得自动写入。共享外壳只控制侧栏、顶部状态和页签可见性；打开折叠区或隐藏视图调用 `revealPanel()`，保留原对象 ID、表单事件与提交锁；密码库锁定回调仍须清除明文。首页 `home/dashboard.js` 只做只读组合，不得新建业务权威或跨币种相加。

按一项功能组织单个文件，复杂功能再拆子文件，边界见[架构](02-architecture.md#文件组织与阅读顺序)。后续维护优先使用现有 Rust／PowerShell 工具，不新增 Python／Node 构建或运行依赖；`scripts/check-web.mjs` 等历史辅助检查仅作开发参考，不作为安装或发布门禁。

## 浏览器与性能

UI 工作区改动可使用下列入口同时启动正常服务和本机模拟邮件提供方（默认端口 `3391`，可用 `PHUB_UI_PORT` 指定空闲端口）：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env PHUB_UI_PORT=3391 /root/Project/scripts/ui-browser-fixture.sh
~~~

该入口调用 `mail_workspace_browser_fixture`，预置 Graph/Gmail 模拟邮件、Hub 草稿及 `tests/support/ui_browser_seed.rs` 构造的日程、记账、资料与冲突样例；密码库由验收者使用夹具的同一把模拟访问密钥初始化。严禁使用真实邮箱、密码、数据库或已有用户浏览器状态；终止后脚本通过停止文件回收进程、对端和临时目录。**重编译正常二进制前须先停止夹具**，避免替换运行中的可执行文件而触发退出身份保护。

按改动范围在代表性桌面尺寸与约 390px 手机尺寸验证真实页面：共享交互核对模块导航、页签键盘切换、深链跳转、编辑关闭、离线草稿恢复、手动冲突、退出与密码库锁定清除；邮件另核对手机返回、独立写信、显式发送、unknown 核对和完整时间分页。

真实 Hosted 的功能回归需要私有 Mox 与回环 DNS/SMTP 接收端（默认 `cargo test` 忽略，仅使用 `/tmp/personal-hub-hosted.*` 与 `mailbox-fixture.test`）：

~~~sh
PHUB_TEST_MOX=1 \
PHUB_TEST_MOX_CONFIG=/tmp/personal-hub-hosted.XXXXXX/mox.conf \
cargo test --locked mail_hosted_actual_provision_imap_send_delivery_and_backup -- --ignored --nocapture

scripts/mail-hosted-hub-fixture.sh /tmp/personal-hub-hosted.XXXXXX/mox.conf
~~~

邮件自动化回归依托 `tests/support/mail_provider/` 的独立 TCP 协议对端（覆盖 Graph v1.0、Gmail v1 与 `mcp/domains.rs`），真实 Hosted 集成通过上述隔离 Mox 入口验证，方法见[自建邮箱](selfhost-mail.md)与[邮件合同](mail.md)。若需单独驱动模拟邮箱或全功能浏览器回归，可分别使用忽略入口 `mail_provider_browser_fixture` 或：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env PHUB_BROWSER_PORT=3307 /root/Project/scripts/calendar-browser-fixture.sh
~~~

该入口（3307）同样配合模拟访问密钥在独立浏览器上下文核对刷新、页面切换、周期账单确认、DevTools 拦截制造未知结果与 ack 截断、原请求重试及 390px `scrollWidth`。

低资源测量优先使用[性能与资源](performance.md#单-cpu-的实际-http-样本)中的 Rust `examples/resource-baseline/`。若需针对大数据规模对比记账／日程／周期账单分页与 SQLite 查询计划，可按需运行旧 Python 性能入口（支持 `--profiles daily large` 与 `--serve-browser large`）：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/performance-baseline.sh
~~~

不为纯文档或路径整理机械重跑完整浏览器/性能矩阵；仅在变更影响查询、展开、校验或渲染时使用相同数据与方法对照。日志和截图仅保存在本地忽略目录。MCP 自动化登记在 `tests/device_sync.rs`（`mcp/` 子目录），Windows 适配器的构建和本机启动配置见[MCP 合同](mcp.md)。

## Android 开发与验收

五应用工程、独立 Windows 工具链、构建副本与 AVD 使用 [android/README.md](../android/README.md) 的 PowerShell 脚本；不在 UNC 上直接执行 Windows Gradle，不在副本改源码。Rust 服务继续沿用本页原有入口。

常用定向任务为 `assembleDebug`、`testDebugUnitTest`、`assembleDebugAndroidTest` 和 `lintDebug`，可通过 `build.ps1 -Tasks` 传入模块限定任务。设备脚本只接受隔离 loopback 服务和模拟密钥文件，先核对独立 AVD 后才安装测试包，不能用构建通过代替真实界面验收。

同步故障注入在 `shared/src/androidTest` 的进程内 `RecoveryProxy` 中，转发到真实 Rust 并分别截断 ACK/成功回执、注入 Room 事务失败、验证旧身份重登和原请求去重（仅编入测试 APK）。截图及日志保留在被忽略的 `android/verification/`，APK 输出至 `android/artifacts/`。

## 安全边界与数据保护

- 当前源码已完成五模块云服务器＋网页范围及隔离验收；未实施真实生产部署，不能把测试结果当作目标主机的网络、安全、长期运行和备份保障。
- 不打印、保存、上传用户私钥、API 密钥、邮箱凭证、密码库、真实财务资料。
- `.env`、SSH 身份、数据库、备份、编译产物及临时日志应受到合理忽略与目录权限保护。
- 未经授权不修改宿主 Windows 配置、Windows 代理应用、其他 WSL 发行版、其他磁盘分区或用户原有项目。
- 不随意更改模板网络、systemd、locale 或包管理器策略；若确认问题，优先最小修正且保留回退方式。
- 不将临时实验行为记录为“已验证可靠的长期系统能力”。
- 密码库已按[安全模型](vault.md#安全算法与威胁边界)在浏览器加解密，服务器只保存密文和有限元数据；开发验证仅使用模拟秘密，不导入真实密码。
- Gmail／Outlook／自建 Mox 正式只读适配器及授权入口已实现并经隔离协议验证；开发任务不因此获准连接真实邮箱、读取真实邮件或变更真实邮箱部署。部署配置与能力差异见[邮件合同](mail.md)。

开发验证与清理使用私有临时库和模拟凭据。源码交付按[Git 工作流](10-git-workflow.md)核对文件。初始环境验收记录保存在本地忽略的 `docs/environment-report-2026-10-23.md` 与 `docs/environment-evidence-2026-10-23/`。
