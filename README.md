# Personal Hub

Rust 模块化单体的个人自托管管理系统（Cargo workspace：`personal-hub`、`probe-core`、`agent`）。单个主服务、SQLite 数据库和内置原生网页提供 **日程、记账、资料、邮件、密码库** 五个内置核心模块及独立的 **探针** 模块，运行无需 Python、Node 或前端构建服务；自建域名邮箱时另运行 Mox，负责入站 SMTP 收信与 IMAP 原件保存。

> 单所有者开发版，使用空目录初始化。网页、Android 和 MCP 在本机从同一把 `phubk2_` 访问密钥派生登录凭据。密码库使用独立派生材料。工作台可查看和撤销会话。

五个独立原生 [Android 应用](android/README.md) 使用各自的会话和 Room 数据库。当前阶段暂不重构 Android 客户端，保留现有 Android 接口和模块方向，完整的离线增删改和自动同步仍尚未实现。网页和 MCP 在线提交，保存不需要服务端确认同步进度。

- **日程**：项目／时期、层次结构、任务主要归属与多关联、子任务、多执行时段、独立完成时间、重复事件/待办及网页提醒；**日程模块整体尚未完成**，边界见[产品范围](docs/01-product-scope.md)与[日程合同](docs/time.md)。
- **记账**：八币种账户、精确八位小数账本、转账、余额调整、月预算汇总与每月周期账单（每笔动账须明确操作）。
- **资料**：笔记、文件（32 MiB BLOB）与书签、分类标签、有限跨模块关联及全文外元数据搜索，见[资料合同](docs/material.md)。
- **邮件**：连接 Gmail、Outlook 和自建 Mox 纯只读收信，支持 HTML 沙箱预览、附件与 Hub 本地整理。见[邮件合同](docs/mail.md)和[自建邮箱指南](docs/selfhost-mail.md)。
- **密码库**：浏览器通过 Web Crypto 在本机加解密，服务端仅存密文外壳，见[密码库与安全模型](docs/vault.md)。
- **探针**：独立 `probe.sqlite3` 与 `.probe.key` 存储多 VPS 指标、三网质量、服务检测与 IP 质量，不进入五业务模块同步流，见[探针](docs/probe.md)。

当前使用 **SQLite schema 27、变化协议 16、模块分页协议 3、备份格式 1、Room schema 2**。不升级历史数据库或备份。

## 使用与开发

工作台与五个模块共享浏览器登录会话。首页展示今日任务与最近流水，顶栏提供连接状态和网页更新入口。参见[网页说明](docs/web.md)。

本地隔离预览使用临时数据库和模拟邮箱。先打开 UI_BROWSER_INVITE_FILE 中的链接，再输入 UI_BROWSER_KEY_FILE 中的模拟密钥。

~~~bash
./scripts/ui-browser-fixture.sh
~~~

- **安装与部署**：Linux 打包、私有目录安装、升级、备份恢复及 systemd/Caddy 模板见[安装与部署](docs/deployment.md)。
- **日常使用与 API**：密钥初始化/轮换、页面操作、HTTP 接口与本机备份恢复见[运行指南](docs/operations.md)。
- [本地 AI / MCP](docs/mcp.md) 使用同一二进制内置的 stdio 适配器，密码库只公开非秘密状态。
- **开发与完整门禁**：定向测试、浏览器/Mox 夹具、质量门禁及安全边界见[开发指南](docs/development.md)，协作遵循 [AGENTS](AGENTS.md) 与 [Git 工作流](docs/10-git-workflow.md)。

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
| [认证与同步](docs/26-owner-access-sync-design.md) | 单密钥、多会话、版本、分页与幂等 |
| [网页搜索与离线](docs/web.md) | 全局搜索、弱引用、静态壳和本地缓存 |

### 五模块现行合同

| 文档 | 维护内容 |
|---|---|
| [日程合同](docs/time.md) | 项目／时期与子任务、多执行时段与完成时间、重复待办及网页提醒边界 |
| [记账合同](docs/finance.md) | 当前记账、周期账单和页面规则 |
| [资料合同](docs/material.md) | `/materials`、笔记／文件／书签、分类标签、有限关联及文件备份 |
| [邮件合同与配置](docs/mail.md) | `/mail`、只读收信、HTML 沙箱预览、本地整理、OAuth、附件备份 |
| [自建域名邮箱](docs/selfhost-mail.md) | 自建 Mox 入站 SMTP/IMAP 托管、开户、备份与一次性迁移 |
| [密码库与安全模型](docs/vault.md) | 浏览器加解密、安全算法与威胁边界、恢复与限制 |

### 跨端、开发与运维

| 文档 | 维护内容 |
|---|---|
| [五个 Android App 接入](docs/native-clients.md) | 模块范围、原生授权、独立分页／确认、恢复及明确写入合同 |
| [MCP 使用](docs/mcp.md) | 工具、配置、分页与未确认请求 |
| [运行指南](docs/operations.md) | 使用、配置、HTTP 与备份恢复 |
| [安装与部署](docs/deployment.md) | 发布包、安装、升级、systemd／HTTPS 模板、恢复和上线验收 |
| [开发指南与安全边界](docs/development.md) | 验收入口、测试责任、脚本审计及安全边界与数据保护 |
| [性能与资源](docs/performance.md) | 资源边界、局部测量与网页日常操作 P0 性能对照 |
| [Git 工作流](docs/10-git-workflow.md) | 分支协作、本地环境约束与源码交付核对 |

### Android 分册

| 文档 | 维护内容 |
|---|---|
| [Android 日程与记账](docs/android/time-finance.md) / [资料与邮件](docs/android/mail-material.md) | 原生界面入口、HTTP 对接与设备验收矩阵 |
| [Android 邮件来源与自建邮箱](docs/android/mail-providers.md) | Gmail／Outlook／Hosted 客户端合同与隔离验证 |
| [Android 密码库](docs/android/vault.md) / [同步与恢复验证](docs/android/recovery-validation.md) | 原生格式 1 加密边界、故障注入与 CLI 整库恢复验证 |

历史各阶段交付与验收报告已统一归档在 Git 标签 `archive/milestone-reports-2026-11`。

私有仓库：[orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)。
