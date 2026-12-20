# Personal Hub

Rust 模块化单体的个人自托管管理系统（Cargo workspace：`personal-hub`、`probe-core`、`agent`）。单个主服务、SQLite 数据库和内置原生网页提供 **日程、记账、资料、邮件、密码库** 五个内置核心模块及独立的 **探针** 模块，运行无需 Python、Node 或前端构建服务；自建域名邮箱时另运行 Mox，负责入站 SMTP 收信与 IMAP 原件保存。

> **开发版登录协议已更新。** 网页和 MCP 在本机从同一把 `phubk2_` 访问密钥派生登录凭证。网页同时派生密码库密钥。旧版登录和密码库没有自动迁移，请保留旧实例及备份。旧客户端会直接发送输入内容，**不要在旧网页、旧 MCP 或现有 Android App 中输入新密钥**。见[登录说明](docs/operations.md#本机密钥管理与旧库转换)。

五个模块分别对应五个独立原生 Android App（`0.2.0-dev / versionCode 2`，Room schema 1），各端本地数据与同步身份独立，只有网页聚合。Android 源码与构建脚本见 [android/](android/README.md)，服务端接入合同见[客户端合同](docs/native-clients.md)。

- **日程**：项目／时期、层次结构、任务主要归属与多关联、子任务、多执行时段、独立完成时间、重复事件/待办及网页提醒；**日程模块整体尚未完成**，边界见[产品范围](docs/01-product-scope.md)与[日程合同](docs/time.md)。
- **记账**：八币种账户、精确八位小数账本、转账、余额调整、月预算汇总与每月周期账单（每笔动账须明确操作）。
- **资料**：笔记、文件（32 MiB BLOB）与书签、分类标签、有限跨模块关联及全文外元数据搜索，见[资料合同](docs/material.md)。
- **邮件**：连接 Gmail、Outlook 和自建 Mox 纯只读收信，支持 HTML 沙箱预览、附件与 Hub 本地整理。见[邮件合同](docs/mail.md)和[自建邮箱指南](docs/selfhost-mail.md)。
- **密码库**：浏览器通过 Web Crypto 在本机加解密，服务端仅存密文外壳，见[密码库与安全模型](docs/vault.md)。
- **探针**：独立 `probe.sqlite3` 与 `.probe.key` 存储多 VPS 指标、三网质量、服务检测与 IP 质量，不进入五业务模块同步流，见[探针](docs/probe.md)。

当前运行版本为 **schema 26、全量同步协议 16、模块同步合同 3、冲突 API 1、备份格式 1**；资源目标为 **1 核、2 GB 内存、1 GB Swap**，详见[性能与资源](docs/performance.md)。旧库与客户端切换见[Schema 24 数据切换](docs/mail.md#schema-24-数据切换)。系统只有一个所有者，网页须先通过[私人邀请](docs/deployment.md#https-入口)授权浏览器。网页与本地 MCP 使用访问密钥换取会话，各端保有独立同步身份，并发修改保存共同基准与候选由所有者手动决定，离线草稿边界见[网页离线](docs/web.md#网页本地草稿与离线使用)。目前均已通过隔离协议与模拟端验证；**真实外部 OAuth 授权、真实外部 SMTP 入站、API 29 实机与生产部署尚未执行**。

## 使用与开发

工作台和五个模块从首屏统一使用深色，共享侧栏、顶栏与本地 Basecoat 1.1.0 样式。工作台只读展示今日任务与最近流水，顶栏显示网页更新提示，「状态与本机草稿」集中提供恢复和更新确认入口。[网页外壳使用说明](docs/web.md#静态网页外壳)

本地隔离预览使用临时数据库和模拟邮箱。先打开 UI_BROWSER_INVITE_FILE 中的链接，再输入 UI_BROWSER_KEY_FILE 中的模拟密钥。

~~~bash
./scripts/ui-browser-fixture.sh
~~~

- **安装与部署**：Linux 打包、私有目录安装、升级、备份恢复及 systemd/Caddy 模板见[安装与部署](docs/deployment.md)。
- **日常使用与 API**：密钥初始化/轮换、页面操作、HTTP 接口与本机备份恢复见[运行指南](docs/operations.md)。
- **本地 AI / MCP**：同一二进制内置 stdio MCP 适配器（81 个工具，只读配置发现 36 个；密码库仅公开非秘密状态），配置与恢复边界见[MCP 使用](docs/mcp.md)。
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
| [认证与同步冲突](docs/26-owner-access-sync-design.md) | 访问密钥、会话、独立同步身份和手动决定 |
| [网页搜索与离线](docs/web.md) | 五模块首页全局搜索、弱引用跳转、静态壳、独立草稿与重连核对 |

### 五模块现行合同

| 文档 | 维护内容 |
|---|---|
| [日程合同](docs/time.md) | 项目／时期与子任务、多执行时段与完成时间、重复待办及网页提醒边界 |
| [记账合同](docs/finance.md) | 当前记账、周期账单和页面规则 |
| [资料合同](docs/material.md) | `/materials`、笔记／文件／书签、分类标签、有限关联及文件备份 |
| [邮件合同与配置](docs/mail.md) | `/mail`、只读收信、HTML 沙箱预览、本地整理、OAuth、Schema 24 切换与附件备份 |
| [自建域名邮箱](docs/selfhost-mail.md) | 自建 Mox 入站 SMTP/IMAP 托管、开户、备份与一次性迁移 |
| [密码库与安全模型](docs/vault.md) | 浏览器加解密、密文草稿、安全算法与威胁边界、恢复与限制 |

### 跨端、开发与运维

| 文档 | 维护内容 |
|---|---|
| [五个 Android App 接入](docs/native-clients.md) | 模块范围、原生授权、独立分页／确认、恢复及明确写入合同 |
| [MCP 使用](docs/mcp.md) | 工具、配置、基线与未确认请求 |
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
