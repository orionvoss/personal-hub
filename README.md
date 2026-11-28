# Personal Hub

Rust 模块化单体的个人自托管管理系统。单个主服务、SQLite 数据库和内置原生网页提供 **日程、记账、资料、邮件、密码库** 五个内置核心模块，运行无需 Python、Node 或前端构建服务；自建域名邮箱时另运行 Mox，负责 SMTP、IMAP 原件与持久投递队列。

五个模块分别对应五个独立原生 Android App（`0.2.0-dev / versionCode 2`，Room schema 1），各端本地数据与同步身份独立，只有网页聚合。Android 源码与构建脚本见 [android/](android/README.md)，服务端接入合同见[客户端合同](docs/native-clients.md)。

- **日程**：项目／时期、层次结构、任务主要归属与多关联、子任务、多执行时段、独立完成时间、重复事件/待办及网页提醒；**日程模块整体尚未完成**，边界见[产品范围](docs/01-product-scope.md)。
- **记账**：八币种账户、精确八位小数账本、转账、余额调整、月预算汇总与每月周期账单（每笔动账须明确操作）。
- **资料**：笔记、文件（32 MiB BLOB）与书签、分类标签、有限跨模块关联及全文外元数据搜索，见[资料合同](docs/material.md)。
- **邮件**：连接 Gmail、Outlook 和自建 Mox 收信，支持正文、附件与 Hub 本地整理。见[邮件合同](docs/mail.md)和[自建邮箱指南](docs/selfhost-mail.md)。
- **密码库**：浏览器／客户端本机 Web Crypto 与 JCA 加解密，服务端仅存密文外壳，见[密码库](docs/vault.md)与[安全模型](docs/vault-security.md)。

当前运行版本为 **schema 24、全量同步协议 16、模块同步合同 3、冲突 API 1、备份格式 1**；资源目标为 **1 核、700 MB 内存**，详见[性能与资源](docs/performance.md)。旧库与客户端切换见[邮件数据切换](docs/mail-schema-24-cutover.md)。系统只有一个所有者，网页与本地 MCP 使用访问密钥换取会话，各端保有独立同步身份，并发修改保存共同基准与候选由所有者手动决定，离线草稿边界见[网页离线](docs/web-offline.md)。目前均已通过隔离协议与模拟端验证；**真实外部 OAuth 授权、真实外部 SMTP 收发、API 29 实机与生产部署尚未执行**。

## 使用与开发

网页采用统一侧栏、模块内页签、明暗主题与本地 Basecoat 1.1.0，首页工作台只读展示今日任务与最近流水，恢复与草稿入口收进顶部状态详情。本地隔离预览（临时库＋模拟邮箱，不接触体验库）：

~~~bash
./scripts/ui-browser-fixture.sh
~~~

- **安装与部署**：Linux 打包、私有目录安装、升级、备份恢复及 systemd/Caddy 模板见[安装与部署](docs/deployment.md)。
- **日常使用与 API**：密钥初始化/轮换、页面操作、HTTP 接口与本机备份恢复见[运行指南](docs/operations.md)。
- **本地 AI / MCP**：同一二进制内置 stdio MCP 适配器（81 个工具，只读配置发现 36 个；密码库仅公开非秘密状态），配置与恢复边界见[MCP 使用](docs/mcp.md)。
- **开发与完整门禁**：定向测试、浏览器/Mox 夹具及质量门禁见[开发指南](docs/development.md)，协作遵循 [AGENTS](AGENTS.md) 与 [Git 工作流](docs/10-git-workflow.md)。

Windows PowerShell 中的完整开发验收入口：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

## 文档导航

### 核心总览与架构

| 文档 | 维护内容 |
|---|---|
| [产品范围](docs/01-product-scope.md) | 既定需求、完成边界和候选能力 |
| [架构](docs/02-architecture.md) | 源码职责、数据权威、事务和兼容合同 |
| [认证与同步冲突](docs/26-owner-access-sync-design.md) | 访问密钥、会话、独立同步身份和手动决定 |
| [搜索与关联](docs/search.md) | 五模块首页、六类非秘密对象搜索和原对象跳转 |
| [网页离线](docs/web-offline.md) | 静态壳、独立草稿和重连核对 |

### 五模块现行合同

| 文档 | 维护内容 |
|---|---|
| [项目／时期与子任务](docs/time-projects.md) | 当前日程关系、日期、移动／完成／删除和 API 规则 |
| [执行时段](docs/time-execution.md) / [重复待办与提醒](docs/time-recurring-todos.md) | 多时段、独立完成时间、日期重复实例与浏览器提醒边界 |
| [记账合同](docs/finance.md) | 当前记账、周期账单和页面规则 |
| [资料合同](docs/material.md) | `/materials`、笔记／文件／书签、分类标签、有限关联及文件备份 |
| [邮件合同与配置](docs/mail.md) | `/mail`、邮箱授权、来源副本、草稿、显式发送及附件备份 |
| [Gmail/Outlook OAuth](docs/mail-oauth.md) / [自建域名邮箱](docs/selfhost-mail.md) | 外部 OAuth 应用配置、Mox SMTP/IMAP 托管与备份迁移 |
| [密码库](docs/vault.md) / [安全模型](docs/vault-security.md) | 浏览器加解密、密文草稿、恢复与限制 |

### 跨端、开发与运维

| 文档 | 维护内容 |
|---|---|
| [五个 Android App 接入](docs/native-clients.md) | 模块范围、原生授权、独立分页／确认、恢复及明确写入合同 |
| [MCP 使用](docs/mcp.md) | 工具、配置、基线与未确认请求 |
| [运行指南](docs/operations.md) | 使用、配置、HTTP 与备份恢复 |
| [安装与部署](docs/deployment.md) | 发布包、安装、升级、systemd／HTTPS 模板和恢复 |
| [开发指南](docs/development.md) | 验收入口、测试责任和工具用途 |
| [性能与资源](docs/performance.md) | 资源边界、局部测量及结果解释 |
| [安全边界](docs/07-safety-and-report.md) / [Git 工作流](docs/10-git-workflow.md) | 数据保护与源码交付 |

### Android 分册与历史归档

| 文档 | 维护内容 |
|---|---|
| [Android 日程与记账](docs/android/time-finance.md) / [资料与邮件](docs/android/mail-material.md) | 原生界面入口、HTTP 对接与设备验收矩阵 |
| [Android 邮件来源与自建邮箱](docs/android/mail-providers.md) | Gmail／Outlook／Hosted 客户端合同与隔离验证 |
| [Android 密码库](docs/android/vault.md) / [同步与恢复验证](docs/android/recovery-validation.md) | 原生格式 1 加密边界、故障注入与 CLI 整库恢复验证 |
| [阶段交付索引](docs/06-phase-one.md) | 全部 26 份阶段交付与验收报告（`docs/history/`）及 Android 分册索引 |

历史交付报告统一归档在 `docs/history/`，通过[阶段交付索引](docs/06-phase-one.md)查阅；[术语与范围澄清](docs/25-product-scope-clarification.md)保留正式模块命名及项目／子任务归属决定。

私有仓库：[orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)。
