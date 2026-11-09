# Personal Hub

Rust 模块化单体的个人自托管管理系统。已交付在线日历、待办、多币种记账、筛选/月预算，以及每月周期账单的计划、待处理和手动入账闭环。AI 可通过本地 stdio MCP 工具查询和管理这些现有业务。

正式模块名称为 **日程、记账、资料、邮件、密码库**。**项目与子任务属于日程模块的既定范围，当前尚未实现，因此日程整体尚未完成。** 已交付的日历、待办和 MCP 接入是其中已验收的子范围；完整状态见[产品范围](docs/01-product-scope.md)，本次术语与完成边界澄清见[记录](docs/25-product-scope-clarification.md)。

系统只有一个所有者，各端操作同一份逻辑数据。网页使用账号密码登录，刷新和日程/记账切换保持会话；MCP 首次用同一账号密码登录，随后无交互运行，不再发放或选择设备凭据文件。认证与每端独立同步身份分开。同一对象的并发修改持久保留共同旧值与双方候选，由所有者手动确认。

页面仍是在线入口。持久模拟端已验证离线和在线交错时各自的增量，正式离线客户端尚未交付。当前源码职责与版本见[架构](docs/02-architecture.md)，接入和同步规则见[认证与冲突合同](docs/26-owner-access-sync-design.md)。本阶段的修复和实测见[工程整理与质量巩固报告](docs/28-engineering-consolidation.md)。

## 开始使用

[运行指南](docs/operations.md)包含构建、唯一账号初始化、账密登录、退出与撤销、页面、API、备份与恢复。所有者按指南选择实例。

[MCP 使用与工具合同](docs/mcp.md)提供 53 个工具、账号登录、独立状态目录、完整基线和冻结请求重试。AI 客户端在本机通过 stdio 启动适配器，Windows 直接运行 personal-hub.exe。适配器通过同一个 HTTPS 域名访问 Linux 服务器的正式 API，开发实例也可使用回环 HTTP。

Windows PowerShell 的完整开发验收入口：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

[开发指南](docs/development.md)说明针对性测试、共享夹具、浏览器冒烟、性能方法和各脚本的独立用途。日常协作遵循 [AGENTS](AGENTS.md) 和 [Git 工作流](docs/10-git-workflow.md)。

## 文档导航

| 入口 | 唯一维护职责 |
|---|---|
| [产品范围](docs/01-product-scope.md) | 产品目标、完成边界和业务推进顺序 |
| [模块术语与范围澄清](docs/25-product-scope-clarification.md) | 日程/记账的正式名称、项目与子任务的既定归属，以及阶段验收与模块整体完成的区别 |
| [架构](docs/02-architecture.md) | 当前源码职责、权威、事务和兼容合同 |
| [认证与同步冲突](docs/26-owner-access-sync-design.md) | 单所有者账密接入、独立同步身份、手动决定、迁移和兼容合同 |
| [运行指南](docs/operations.md) | 使用、配置、HTTP 与备份恢复 |
| [开发指南](docs/development.md) | 验证入口、测试与工具导航 |
| [MCP 使用](docs/mcp.md) / [原 MCP 交付报告](docs/24-mcp-delivery.md) | 当前工具/配置/未知结果；阶段 24 保留原接入交付证据 |
| [阶段路线与历史索引](docs/06-phase-one.md) | 阶段完成记录；链接到各阶段原报告 |
| [安全边界](docs/07-safety-and-report.md) / [Git 工作流](docs/10-git-workflow.md) | 数据保护与源码交付 |
| [记账合同](docs/finance.md) | 当前记账与周期账单规则、API 和页面 |
| [工程整理与质量巩固报告](docs/28-engineering-consolidation.md) | 本阶段发现、修复、覆盖映射和实测 |

前端按 `web/time/`、`web/finance/` 组织，Rust 记账查询与持久化分别在 `src/modules/finance/queries/`、`storage/`，进程合同测试按 `core/time/finance` 归组。具体入口和依赖见[架构](docs/02-architecture.md)，运行与完整验收入口保持。

历史交付报告（包括[领域源码整理](docs/23-domain-organization.md)和[单所有者接入](docs/27-owner-access-sync-delivery.md)）保留当时的路径、版本与测试成绩。当前状态维护在上表相应合同中。

私有仓库：[orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)。
