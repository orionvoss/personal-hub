# Personal Hub

Rust 模块化单体的个人自托管管理系统。已交付在线日历、待办、多币种记账、筛选/月预算，以及每月周期账单的计划、待处理和手动入账闭环。AI 可通过本地 stdio MCP 工具查询和管理这些现有业务。

正式模块名称为 **日程、记账、资料、邮件、密码库**。**项目与子任务属于日程模块的既定范围，当前尚未实现，因此日程整体尚未完成。** 已交付的日历、待办和 MCP 接入是其中已验收的子范围；完整状态见[产品范围](docs/01-product-scope.md)，本次术语与完成边界澄清见[记录](docs/25-product-scope-clarification.md)。

本机页面是当前服务的在线入口。当前版本、数据权威和源码导航统一见[架构](docs/02-architecture.md)；五个模块的目标、已完成边界及后续顺序见[产品范围](docs/01-product-scope.md)。

## 开始使用

[运行指南](docs/operations.md)包含构建、设备授权、启动、页面操作、API、备份与新路径恢复。所有者按指南选择自己的实例；验收使用隔离临时库。

[MCP 使用与工具合同](docs/mcp.md)提供 49 个工具、专用设备配置、只读/读写边界、完整恢复基线、冻结请求重试及 Windows 经 wsl.exe 启动的 Codex 模板。MCP 模式只连接明确指定的已运行服务，不打开默认数据库；当前交付的传输为本地 stdio。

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
| [运行指南](docs/operations.md) | 使用、配置、HTTP 与备份恢复 |
| [开发指南](docs/development.md) | 验证入口、测试与工具导航 |
| [MCP 使用](docs/mcp.md) / [MCP 交付报告](docs/24-mcp-delivery.md) | 工具、协议/传输、配置、未知结果与本轮真实客户端验收 |
| [阶段路线与历史索引](docs/06-phase-one.md) | 阶段完成记录；链接到各阶段原报告 |
| [安全边界](docs/07-safety-and-report.md) / [Git 工作流](docs/10-git-workflow.md) | 数据保护与源码交付 |
| [记账合同](docs/finance.md) / [周期账单报告](docs/22-recurring-bills-delivery.md) | 当前记账与周期账单规则、API、页面及最近验收证据；[记账基础报告](docs/21-finance-delivery.md)保留历史事实 |
| [领域源码整理报告](docs/23-domain-organization.md) | 当前目录映射、页面状态边界、本轮覆盖与验收；[阶段 20](docs/20-repository-organization.md)保留历史整理证据 |

前端按 `web/time/`、`web/finance/` 组织，Rust 记账查询与持久化分别在 `src/modules/finance/queries/`、`storage/`，进程合同测试按 `core/time/finance` 归组。具体入口和依赖见[架构](docs/02-architecture.md)，运行与完整验收入口保持。

阶段报告 08、09、11–24（包括 15、20、23 的整理报告）保留当时事实、旧路径与测试成绩，不作为当前状态的重复维护位置。本地忽略的环境文档、证据及交接包按原约定保留。

私有仓库：[orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)。
