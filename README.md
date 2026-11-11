# Personal Hub

Rust 模块化单体的个人自托管管理系统。一个主要服务、SQLite 数据库和内置原生网页，提供 **日程、记账、资料、邮件、密码库** 五个模块。Hub 运行无需 Python、Node 或前端构建服务；自行托管域名邮箱时另运行 Mox，负责 SMTP、邮箱原件和持久投递队列。

五个模块分别对应五个原生 Android App，本地数据各自独立，网页才聚合。Android 源码在 [android/](android/README.md)，各 App 直接复用领域 HTTP、独立程序身份与模块同步。构建、安装及实际验收状态见[Android 实施与交付](docs/34-android-implementation.md)，权威接入合同见[客户端合同](docs/native-clients.md)。

日程包含项目／子任务、多执行时段、重复待办和网页提醒，模块整体仍未完成；记账保留精确多币种账本及明确确认的周期账单。[资料](docs/material.md)管理笔记、文件和书签；[邮件](docs/mail.md)接入 Gmail 官方 API、Outlook Graph 和自有服务器的 Mox，保留旧 cloud-mail 适配器；[密码库](docs/vault.md)在客户端本机加解密。首页提供统一搜索和有限跨模块引用，完整边界见[产品范围](docs/01-product-scope.md)。

当前为 schema **23**、全量同步协议 **15**、模块同步合同 **2**、冲突 API **1**、备份格式 **1**。邮件凭据用独立服务器密钥加密；Hub 备份包含已同步的实际邮件 BLOB，但不包含该密钥。Mox 原件、账户和队列另按[自建邮箱备份流程](docs/selfhost-mail.md)保存。

五个独立 App 协同升级至 0.2.0-dev / versionCode 2，保留原开发签名和 Room schema 1。新邮件阶段实现、隔离验证、真实账号及生产状态分别记录在[本阶段台账](docs/35-mail-next-stage.md)；旧 schema 22 的 96 项单元、174 项集成／进程成绩见[模块同步历史交付](docs/33-module-client-sync.md)，不作为新增能力的证据。

资源目标为 **1 核、700 MB 内存**。旧 Hub 的单 CPU、700 MB 隔离样本不能证明新增 Mox 后达标；整套组件的新测量与覆盖边界见[性能与资源](docs/performance.md)及本阶段台账。

五模块云服务器＋网页既定阶段范围已交付，并通过隔离定向和浏览器验证。随后完成[单人日常使用打磨](docs/32-solo-daily-polish.md)：待办快捷完成、简化新增与有效偏好恢复、记账明确复用、邮件完整时间分页及恢复状态说明；完整验收通过 91 项单元和 161 项进程／HTTP 测试。具体证据与历史见[交付清单](docs/30-web-product-progress.md)和[UI 交付记录](docs/31-ui-redesign.md)。未接入真实邮箱、真实密码或真实用户数据，未执行生产部署。

系统只有一个所有者。网页与 MCP 使用访问密钥换取会话，各端具有独立同步身份；同一对象的并发修改保留候选，由所有者手动决定。网页可保存独立本机草稿并在重连后明确提交，密码库只保存加密内容；具体边界见[网页离线](docs/web-offline.md)。

## 使用与开发

当前网页采用统一侧栏、模块内页签和明暗主题；工作台显示实际今日任务与最近流水，日常恢复工具收进状态详情。五模块 UI 重设计的变化、隔离浏览器验证与资源成本见 [UI 交付记录](docs/31-ui-redesign.md)。本地预览可运行 `scripts/ui-browser-fixture.sh`，它使用独立临时库与模拟邮箱，不读取体验库。

[Linux 安装与部署](docs/deployment.md)提供构建打包、私有目录安装、启动、升级、恢复、诊断，以及 systemd／Caddy HTTPS 模板。首次安装后需在本机终端初始化访问密钥；正式域名、TLS 和邮箱授权由实际部署者配置。

[运行指南](docs/operations.md)提供本机试用、初始化和轮换密钥、邮箱配置与授权、页面、API 与备份恢复。[MCP 使用](docs/mcp.md)提供 87 个工具，只读配置发现 37 个（密码库只提供非秘密状态）：Windows 可直接运行原生适配器，以 stdio 连接 AI 客户端，再通过 HTTPS 访问服务；开发实例也支持回环 HTTP。

Windows PowerShell 中的完整开发验收：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

[开发指南](docs/development.md)说明定向测试、共享夹具、浏览器冒烟与性能工具。协作遵循 [AGENTS](AGENTS.md) 和 [Git 工作流](docs/10-git-workflow.md)。

## 文档导航

| 当前文档 | 维护内容 |
|---|---|
| [产品范围](docs/01-product-scope.md) | 既定需求、完成边界和候选能力 |
| [架构](docs/02-architecture.md) | 源码职责、数据权威、事务和兼容合同 |
| [认证与同步冲突](docs/26-owner-access-sync-design.md) | 访问密钥、会话、独立同步身份和手动决定 |
| [五个 Android App 接入](docs/native-clients.md) | 模块范围、原生授权、独立分页／确认、恢复及明确写入合同 |
| [运行指南](docs/operations.md) | 使用、配置、HTTP 与备份恢复 |
| [安装与部署](docs/deployment.md) | 发布包、安装、升级、systemd／HTTPS 模板和恢复 |
| [搜索与关联](docs/search.md) | 五模块首页、六类非秘密对象搜索和原对象跳转 |
| [项目／时期与子任务](docs/time-projects.md) | 当前日程关系、日期、移动／完成／删除和 API 规则 |
| [执行时段](docs/time-execution.md) / [重复待办与提醒](docs/time-recurring-todos.md) | 多时段、独立完成时间、日期重复实例与浏览器提醒边界 |
| [记账合同](docs/finance.md) | 当前记账、周期账单和页面规则 |
| [资料合同](docs/material.md) | `/materials`、笔记／文件／书签、分类标签、有限关联及文件备份 |
| [邮件合同与配置](docs/mail.md) | `/mail`、邮箱授权、来源副本、草稿、显式发送及附件备份 |
| [密码库](docs/vault.md) / [安全模型](docs/vault-security.md) | 浏览器加解密、密文草稿、恢复与限制 |
| [网页离线](docs/web-offline.md) | 静态壳、独立草稿和重连核对 |
| [MCP 使用](docs/mcp.md) | 工具、配置、基线与未确认请求 |
| [开发指南](docs/development.md) | 验收入口、测试责任和工具用途 |
| [性能与资源](docs/performance.md) | 资源边界、局部测量及结果解释 |
| [服务端稳定性审计](docs/36-server-performance-stability.md) | 邮件／查询／上传／停机缺陷、备份与认证优化及验证证据 |
| [单人日常使用打磨](docs/32-solo-daily-polish.md) | 操作步骤、偏好与复用边界、时间分页、隔离预览及实际截图 |
| [安全边界](docs/07-safety-and-report.md) / [Git 工作流](docs/10-git-workflow.md) | 数据保护与源码交付 |

历史交付报告归档在 `docs/history/`，通过[阶段索引](docs/06-phase-one.md)查阅；报告中的旧命令和成绩仅说明当时状态。[术语与范围澄清](docs/25-product-scope-clarification.md)保留日程／记账名称及完成边界的决定。

私有仓库：[orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)。
