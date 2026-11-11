# 阶段交付索引

当前需求与完成边界以[产品范围](01-product-scope.md)为准；实现与版本见[架构](02-architecture.md)，使用和验收见[运行指南](operations.md)、[开发指南](development.md)。

日程的项目／时期、子任务、多执行时段、重复待办、网页提醒与离线闭环，以及其余四模块和公共能力，已完成本次 Linux＋HTTPS 网页范围交付，证据见[交付清单](30-web-product-progress.md)。原生客户端、扩展及真实外部接入不属于该结论。历史报告中的“完成”只适用于当次交付范围；后续维护结果按日期和实际范围单独记录。

## 历史报告

历史报告集中在 `docs/history/`，保留当时的设计、路径、版本、测试成绩和限制。旧认证命令、配置示例及试用实例状态只作为历史证据；当前接入以[认证与冲突合同](26-owner-access-sync-design.md)、[运行指南](operations.md)和[MCP 合同](mcp.md)为准。以下按交付顺序索引，不再重复每份报告的验收清单。

| 交付范围 | 原报告 |
|---|---|
| 最小服务器：配置、健康检查、正常退出 | [08 服务器底座](history/08-server-foundation.md) |
| SQLite 持久化与原子迁移 | [09 持久化底座](history/09-persistence-foundation.md) |
| 身份、record 同步、幂等与确认 | [11 设备与同步](history/11-device-sync-foundation.md) |
| 一致备份、新路径恢复与完整基线 | [12 备份恢复](history/12-backup-restore-foundation.md) |
| 待办基础与同步 | [13 待办](history/13-time-todo-foundation.md) |
| 单次事件与月／周／议程页面 | [14 日历核心](history/14-calendar-core.md) |
| 应用、核心与领域源码归位 | [15 源码组织](history/15-source-organization.md) |
| 重复系列与单次例外 | [16 重复事件](history/16-recurring-events.md) |
| 待办截止与日历投影 | [17 截止日期](history/17-todo-deadlines.md) |
| 待办单一计划区间与组合筛选 | [18 待办计划](history/18-todo-planning.md) |
| 日历基础子范围：过滤、系列发现、例外恢复 | [19 日历基础验收](history/19-calendar-completion.md) |
| 测试支持、验收入口与文档整理 | [20 仓库整理](history/20-repository-organization.md) |
| 多币种记账首个闭环 | [21 记账交付](history/21-finance-delivery.md) |
| 每月周期账单与手动确认 | [22 周期账单](history/22-recurring-bills-delivery.md) |
| 领域、前端和测试目录归属 | [23 领域整理](history/23-domain-organization.md) |
| 现有业务的本地 stdio MCP 接入 | [24 MCP 交付](history/24-mcp-delivery.md) |
| 旧账号认证与手动同步冲突 | [27 单所有者接入](history/27-owner-access-sync-delivery.md) |
| 登录互斥、未确认请求与基线恢复修复 | [28 工程巩固](history/28-engineering-consolidation.md) |
| 访问密钥、原生 MCP 与本机试用 | [29 访问密钥验收](history/29-access-key-preview.md) |

[25 术语与范围澄清](25-product-scope-clarification.md)保留正式名称、项目／子任务属于日程及阶段完成边界的决定，其中实施状态按记录日期阅读；[26 认证与冲突合同](26-owner-access-sync-design.md)随实现维护。

## 本地环境资料

阶段 0 的环境发现、模板差异、安装日志及原始交接材料按 Git 工作流留在本地并忽略，不纳入源码归档。已完成的环境验收见本地 `docs/environment-report-2026-10-23.md`。日常开发直接使用[开发指南](development.md)的入口，需要诊断环境时运行 `scripts/check-environment.sh`。
