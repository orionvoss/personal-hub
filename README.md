# Personal Hub

Rust 模块化单体的个人自托管管理系统。正式模块为 **日程、记账、资料、邮件、密码库**。目前已交付日历和待办基础、多币种记账、筛选／月预算、每月周期账单，以及现有能力的本地 stdio MCP 接入。

**项目／时期、层次结构、任务归属／关联与子任务已交付，日程整体未完成。** 网页离线和[密码库](docs/vault.md)主要闭环已实现并隔离验证；[邮件](docs/mail.md)的 Graph／cloud-mail 正式适配器、网页、API、MCP 及实际内容备份已实现，已通过必要隔离验收，未连接真实邮箱。资料及五模块整合继续实施；完整边界和推进顺序见[产品范围](docs/01-product-scope.md)。

当前为 schema **19**、同步协议 **13**、冲突 API **1**、备份格式 **1**。邮件凭据用独立服务器密钥加密；备份包含实际邮件 BLOB，但不包含该密钥。

邮件必要定向检查及浏览器主要闭环已在模拟邮箱中通过，证据见[邮件合同](docs/mail.md)。最终完整 `check-server.sh` 尚未运行；资料及整体产品仍未完成。

系统只有一个所有者。网页与 MCP 使用访问密钥换取会话，各端具有独立同步身份；同一对象的并发修改保留候选，由所有者手动决定。网页可保存独立本机草稿并在重连后明确提交，密码库只保存加密内容；具体边界见[网页离线](docs/web-offline.md)。

## 使用与开发

[运行指南](docs/operations.md)提供本机试用、初始化和轮换密钥、邮箱配置与授权、页面、API 与备份恢复。[MCP 使用](docs/mcp.md)提供 82 个工具，只读配置发现 35 个（密码库只提供非秘密状态）：Windows 可直接运行原生适配器，以 stdio 连接 AI 客户端，再通过 HTTPS 访问服务；开发实例也支持回环 HTTP。

Windows PowerShell 中的完整开发验收：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

[开发指南](docs/development.md)说明定向测试、共享夹具、浏览器冒烟与性能工具。协作遵循 [AGENTS](AGENTS.md) 和 [Git 工作流](docs/10-git-workflow.md)。

## 文档导航

| 当前文档 | 维护内容 |
|---|---|
| [产品范围](docs/01-product-scope.md) | 既定需求、完成边界和推进顺序 |
| [架构](docs/02-architecture.md) | 源码职责、数据权威、事务和兼容合同 |
| [认证与同步冲突](docs/26-owner-access-sync-design.md) | 访问密钥、会话、独立同步身份和手动决定 |
| [运行指南](docs/operations.md) | 使用、配置、HTTP 与备份恢复 |
| [项目／时期与子任务](docs/time-projects.md) | 当前日程关系、日期、移动／完成／删除和 API 规则 |
| [记账合同](docs/finance.md) | 当前记账、周期账单和页面规则 |
| [邮件合同与配置](docs/mail.md) | `/mail`、邮箱授权、来源副本、草稿、显式发送及附件备份 |
| [密码库](docs/vault.md) / [安全模型](docs/vault-security.md) | 浏览器加解密、密文草稿、恢复与限制 |
| [网页离线](docs/web-offline.md) | 静态壳、独立草稿和重连核对 |
| [MCP 使用](docs/mcp.md) | 工具、配置、基线与未确认请求 |
| [开发指南](docs/development.md) | 验收入口、测试责任和工具用途 |
| [安全边界](docs/07-safety-and-report.md) / [Git 工作流](docs/10-git-workflow.md) | 数据保护与源码交付 |

历史交付报告归档在 `docs/history/`，通过[阶段索引](docs/06-phase-one.md)查阅；报告中的旧命令和成绩仅说明当时状态。[术语与范围澄清](docs/25-product-scope-clarification.md)保留日程／记账名称及完成边界的决定。

私有仓库：[orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)。
