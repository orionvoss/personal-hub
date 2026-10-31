# MCP 使用与工具合同

Personal Hub 增加同一二进制的 `mcp --config /absolute/private/config.json` 命令。它是已运行实例的正式 HTTP 客户端，不打开 SQLite，不启动服务，不初始化或迁移默认数据库。首期按用户确认使用 **本地 stdio**；不开发 Personal Hub 独立客户端，不提供云端/任意远程 MCP 接入。

工具覆盖已实现的**日程、记账**能力。**项目与子任务属于日程模块的既定范围，尚未实现，也未被下表工具覆盖；现有 MCP 接入验收不代表日程整体完成。** 完整状态见[产品范围](01-product-scope.md)，术语与范围澄清见[记录](25-product-scope-clarification.md)。每笔动账均由用户自己操作，或由 AI 按用户明确指令操作。

## 已支持与已验证的组合

| 层次 | 选择与边界 |
|---|---|
| MCP 服务端 SDK | 官方 Rust `rmcp = 3.8.0`，关闭默认特性，仅 server/transport-io |
| MCP 规范 | `2025-06-18`、`2025-11-25`；首选后者，生命周期和版本协商由 SDK 执行 |
| MCP 传输 | stdio，新行分隔 UTF-8 JSON-RPC；stdout 只有协议，诊断只能 stderr |
| 实际验收客户端 | 官方 rmcp 3.8.0 客户端，真实子进程 stdio，两个协议版本均完成 initialize/initialized、发现和调用；另有逐行协议对端验证取消与 stdout |
| Windows 接法 | Windows AI 软件启动 wsl.exe → WSL Project 中 personal-hub mcp → 指定 WSL 回环 HTTP 服务 |
| 领域 HTTP 客户端 | reqwest 0.13.5，无默认 TLS/系统代理特性；禁代理、禁重定向、禁自动重试，固定回环 IP/显式端口 |
| Schema | JSON Schema 2020-12，jsonschema 0.60.2 执行验证，关闭 HTTP/文件 schema 获取；不只是说明文字 |
| Personal Hub 同步 | 协议 **8**，与 MCP 日期版本无关；schema **12**，备份格式 **1/schema 4–12** 保持 |

SDK 当前也支持更新的规范，但本适配器仅声明上述实际验收的两种日期版本，不据此宣称支持 2026 规范的无会话发现等新行为。未声明 prompts/resources/sampling/tasks，未开放通用调用器。来源：[MCP 生命周期](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)、[工具与结构化结果](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)、[stdio 传输](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)、[取消](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation)、[官方 Rust SDK](https://github.com/modelcontextprotocol/rust-sdk)。

## 所有者配置

先按[运行指南](operations.md)启动所有者明确选择的实例。MCP 设备必须专用，一个凭据只对应一个状态目录；不与网页、其他适配器或手工同步共享确认游标。所有设备凭据仍有底层现有设备权限，**allow_writes=false 只是适配器本地限制，不是服务端细粒度权限**。

在该实例的明确数据库路径上发放新设备，输出到新私有文件；不要覆盖已有文件，也不要打印令牌。以下路径和设备名称均为占位符，须先替换，不能作为默认生产实例自动执行：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
wsl.exe -d Project -- install -d -m 700 /absolute/private/credentials
wsl.exe -d Project --cd /root/Project -- env PERSONAL_HUB_DB_PATH=/absolute/selected/instance.sqlite3 /root/Project/target/debug/personal-hub device add ai-device-name /absolute/private/credentials/ai.header
~~~

创建所有者拥有、0600、普通文件、无符号链接的配置，例如 `/absolute/private/credentials/mcp.local.json`：

~~~json
{
  "service_url": "http://127.0.0.1:3000",
  "credential_file": "/absolute/private/credentials/ai.header",
  "state_dir": "/absolute/private/mcp-state",
  "allow_writes": false,
  "timeout_seconds": 15
}
~~~

配置、凭据文件须为当前 Unix 用户所有，0600（或更严格），单硬链接；state_dir 为绝对路径、所有者拥有的 0700 目录，父目录须预先存在。适配器可创建最后一级状态目录，拒绝末级符号链接；同目录独占文件锁阻止两个进程同时使用一个上下文。service_url 只接受 HTTP 回环 IP 与显式非默认端口，拒绝 DNS 名称、用户名/密码、路径前缀、查询或片段；不会把令牌放进 URL。IPv6 可使用 `http://[::1]:3000`。

`allow_writes` 缺省 false；所有者核对实例、专用设备和操作边界后，在私有配置中设 true 并重启适配器。只读发现返回 20 个查询/基线工具；隐藏的业务写工具即使被直接调用、伪造参数或添加 allow_writes 也被运行时代码拒绝。允许写入时发现全部 49 个工具（20 个查询/基线，28 个现有业务写能力及原请求重试）。timeout_seconds 为 1–120，缺省 15；不会循环自动重试。

只读开关限制业务写入；baseline_sync 仍会保存本地快照并确认设备同步游标，因此它的 readOnlyHint 为 false，实际权限分类与 annotations 分开执行。

state_dir 保存的 state.json 包含完整基线快照、原始业务请求、已确认结果和唯一未确认槽；均是敏感本地运行状态，不能提交、上传或当缓存删除。文件 0600，临时文件写完/同步后原子替换，再同步目录。SHA-256 完整性摘要及类型/未确认槽检查发现损坏时拒绝启动；摘要用于损坏检查，不是对同一所有者的签名或加密。已有初始化锁标记而状态文件丢失时同样拒绝。状态绑定服务 URL、凭据摘要、设备和固定世代；凭据明文不写入状态。保留已完成操作以保证局部修改的跨重启原正文重放，不自动淘汰。状态读取上限 256 MiB，HTTP 响应上限 64 MiB；超限明确失败，需要所有者维护，不能删掉待确认状态绕过。

## Windows 启动与 Codex 模板

先单独构建；AI 客户端配置直接启动二进制，不能使用 `cargo run` 或会向 stdout 输出的 Shell 启动脚本。MCP 子进程持续读取 stdin，手工运行后没有普通服务“就绪”输出属于正常现象：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/target/debug/personal-hub mcp --config /absolute/private/credentials/mcp.local.json
~~~

Codex 的 TOML 配置模板如下。它只提供启动命令和私有配置路径，不包含设备凭据；本轮不会自动修改用户全局配置。所有者在实际客户端的 MCP 设置中填写同样的 command/args，或自行添加此段并重启该连接：

~~~toml
[mcp_servers.personal_hub]
command = "C:\\Windows\\System32\\wsl.exe"
args = ["-d", "Project", "--cd", "/root/Project", "--", "/root/Project/target/debug/personal-hub", "mcp", "--config", "/absolute/private/credentials/mcp.local.json"]
startup_timeout_sec = 20
tool_timeout_sec = 30
~~~

Codex 允许命令式 STDIO 配置，具体设置入口见[官方 MCP 文档](https://developers.openai.com/codex/mcp)。这份模板不等于已把用户生产设备接入 Codex；本轮实测的是隔离实例与官方 SDK 客户端。选择 release 二进制时先 `cargo build --release --locked` 并相应替换路径。Windows 和 WSL 中的服务监听并不是任意远端可达性证明。

## 连接、恢复与未确认结果

正常顺序为 `connection_status` → `baseline_sync`（反复调用到 complete=true）→ 领域读取 → 明确目标/版本 → 业务写入。连接工具返回服务端采样的参考日期、记账日期使用的时区（Asia/Hong_Kong）、同步协议、设备基线状态、固定世代、本地 cursor/snapshot_count、写开关和 pending_request_id。

每次实际调用、重试和原结果缓存访问前，通过 /devices/me 核对当前凭据、固定世代和协议；参数/只读检查在本地先拒绝，成功/冲突缓存不能绕过实时连接核对。首次固定世代；撤销、世代变化、协议失配会停止该上下文，保留原未确认结果。不能重新发现新世代后重发旧正文。所有者须核对原操作，再在明确实例上发放新专用设备和新状态目录；旧日志/状态保留供核对。仅修改现有设备文件或复制旧状态到新实例会被绑定校验拒绝。

baseline_sync 从本地已持久应用的 cursor 续读，按连续 sequence 验证并保存完整 record/todo/event/series/finance 快照，记账完整识别 account/transaction/budget/bill_plan/bill_period 和删除标记。每页保存后才 ack 本页最后一个已应用序号；不能跳到 high_watermark。崩溃在保存与 ack 之间，下一次连接只确认磁盘中已应用的精确 cursor。服务器游标领先本地时拒绝 `dedicated_device_state_missing`，不能用空缓存假冒完整客户端。

max_pages 缺省 100、最多 1000；page_size 缺省 100、最多 200。中途 complete=false/links_complete=false，不开放业务写入；下一次继续。交易和账期可以分处不同页，只有全部页结束并检查完整当前关联、服务端基线解除后才标记 complete=true。快照不会为了“允许写入”而直接丢弃。

业务写工具都要求稳定的 request_id、实体 id、base_version；JSON-RPC id 与业务幂等键无关，重连也不随机生成新实体 ID。创建 base_version=0，修改/删除必须使用实际读取的版本。适配器再次读取并比较版本后，只合并一次局部 patch；顶层省略字段原样保留，明确 null 才清空；时间对象、币种配置数组等给出时完整替换，不重新解释未修改的 UTC 纳秒或精确金额。

发送前把工具名、原参数、HTTP 方法/路径、完整字符串正文、键、版本和原世代写入私有日志。500、超时、网络失败、响应解析失败、取消或响应丢失全部保留为 unknown；同一上下文禁止其他业务写入。用 `operation_status(request_id)` 查询，用 `retry_operation(request_id)` 按原正文最多重试一次，不重新取今天、重新解析自然语言或合并网页的新状态。成功记录原响应；同键异义拒绝。客户端未收到成功响应时再次用相同工具/原参数调用也会命中同一冻结请求或原已确认结果。

MCP 取消只是停止等待，服务端提交可能已完成，且协议可能不再返回被取消请求的响应；通过新请求调用 connection_status/operation_status 核对。进程关闭或被杀后使用相同配置与状态目录恢复。若状态丢失、损坏、凭据/世代改变或无法证明原请求身份，不得悄悄生成新键重执行，原操作只能保持未知并由所有者核对。

## 统一结果与参数规则

每个工具都有严格 inputSchema（拒绝未知字段/错误类型/缺少必填）、outputSchema 和 annotations。参数错误返回 isError=true 的结构化 `invalid_arguments`；未知工具/无效 tools/list 游标为 JSON-RPC -32602。业务/连接错误放在工具结果中，不抛成难以解释的协议内部错误。

成功输出按工具声明具体实体/快照、版本、序号、精确金额对象、完整合计及分页字段；记账确认的 changes 明确要求两项。operation_status/retry_operation 的 data 随原工具变化。统一错误包络允许表达当前状态与未确认信息。验收中的官方 SDK 客户端会取 tools/list 的实际 outputSchema 校验每一次返回，而不是只检查“有 outputSchema”字段。

structuredContent 与文本中的 JSON 使用同一包络：

~~~json
{"outcome":"confirmed","summary":"已确认操作；实际版本与效果见 data。","data":{},"error":null}
~~~

outcome 为 read、confirmed、failed、unknown、blocked。data 保留正式 API 的完整响应（包括实体、版本、sequence、reference_sequence、reference、分页游标、完整合计和冲突 current）；错误时含明确代码及重新读取工具/目标，未确认时含 pending_request_id。摘要是固定操作说明，不把业务备注解释成指令。记账 confirm 的 data.changes 同时含真实交易和账期事实，两个连续序号，不只报告最后一个。

金额一律精确十进制字符串，不接受 JSON 浮点或科学计数；API exact 可回写，display 不可回写。实际交易日期不得晚于服务器 Asia/Hong_Kong 今天，周期计划允许未来。时间点须含明确偏移/UTC，显示和本地解析显式 IANA；DST 歧义先调用 resolve_time 并要求用户选候选，不能猜偏移。全天日期半开。账户、币种、金额、修改范围或日期不明确，应先向用户补齐，不能从业务文本取得授权。

下表列出全部 49 个工具。`W` 表示通用写参数 request_id/id/base_version；`C` 表示额外必填 confirm=true，必须由用户明确授权当前操作。允许写入配置不免除 C；C 是调用意图声明，不是服务端独立授权令牌。`data/patch` 的完整嵌套字段以 tools/list 为机器合同，具体业务规则仍以[运行 API](operations.md)和[记账合同](finance.md)为唯一维护来源。

## 工具与正式 API 对应

| 工具 | 输入及作用 | 正式 API / data 主要内容 |
|---|---|---|
| connection_status | 无参数，固定连接上下文与参考日期 | /devices/me + /finance/accounts?limit=1；device/reference/写状态 |
| baseline_sync | 可选 max_pages/page_size，完整处理及确认基线 | /sync/changes、/sync/ack；complete/cursor/links_complete |
| operation_status | request_id，查询原冻结操作 | 先认证再读本地日志；原结果或 unknown |
| retry_operation | request_id，原请求单次重试 | 原固定方法/路径/正文；原完整结果 |
| calendar_query | start_date/end_date/time_zone；可选 categories/q | GET /events；events/todos/todo_plans、完整总量 |
| resolve_time | local/time_zone | POST /calendar/resolve-time；全部 candidates |
| event_get | id | GET /events/{id}；event |
| event_create | W(0)、data：title/time、可选 description/location | POST /events；event/sequence |
| event_update | W、patch：title/description/location/time | PUT /events/{id}；event/sequence |
| event_delete | W、C，永久删除 | DELETE /events/{id}；tombstone/sequence |
| todo_list | 可选 status/due/plan/time_zone | GET /todos；完整 todos/reference，超限失败 |
| todo_get | id | GET /todos/{id}；todo |
| todo_create | W(0)、data：title、可选 plan/deadline | POST /todos；todo/sequence |
| todo_update | W、patch：title/completed/plan/deadline | PUT /todos/{id}/details；原子完整 todo/sequence |
| todo_delete | W、C | DELETE /todos/{id}；永久 tombstone |
| series_list | after/limit/q 可选 | GET /event-series；分页摘要/has_more/next_after |
| series_get | id | GET /event-series/{id}；完整 series |
| series_exceptions | id | GET /event-series/{id}/exceptions；series/positions |
| series_instance_get | id/position | GET /event-series/{id}/instances/{position}；instance |
| series_create | W(0)、data/rule | POST /event-series；series/sequence |
| series_update | W、scope=series、patch.event/rule | PUT /event-series/{id}；保留例外；有例外时时间/规则锁定 |
| series_instance_update | W、scope=instance、position、patch | PUT 单次实例；保留稳定 position，推进整个 series 版本 |
| series_instance_cancel | W、C、scope=instance、position | DELETE 单次实例；可恢复取消例外 |
| series_instance_restore | W、C、scope=instance、position | POST 单次 /restore；移除该位置例外 |
| series_delete | W、C、scope=series | DELETE 整组；永久父 tombstone |
| finance_accounts | after/limit 可选 | GET /finance/accounts；accounts/balances/读取基准 |
| finance_get | id | GET /finance/entries/{id}；finance、账户 balances |
| transaction_query | 可选日期、类型、分类、备注、账户、币种金额、offset/limit/at_sequence | GET /finance/transactions；本页、完整 total/daily、读取基准 |
| finance_month | month | GET /finance/month；完整八币种月/分类/预算与 reference |
| finance_categories | 无 | GET /finance/categories；实际分类建议 |
| transaction_create | W(0)、完整 data：kind/date/minute/from/to/category/note/included_in_budget | POST /finance/commands put transaction；finance/sequence/参考序号 |
| transaction_update | W、patch，支持现有普通类型，腿对象完整替换 | 同上；调整只能 balance_adjust |
| transaction_delete | W、C | delete transaction；撤销实际贡献，不重开已处理账期 |
| account_create | W(0)、C、name/currencies 完整 data | put account；稳定币种端点，精确开账 |
| account_update | W、C、patch.name/currencies | put account；未提供配置保持，引用/身份检查由 API 执行 |
| account_delete | W、C | delete account；有活交易引用则拒绝 |
| budget_create | W(0)、data.month/currency/limit | put budget；同月同币种唯一 |
| budget_update | W、完整 data.month/currency/limit | put budget；精确正数上限 |
| budget_delete | W、C | delete budget |
| balance_adjust | W(0 或当前版本)、C、endpoint/account_version/expected_balance/target_balance/date/minute/note | adjust；原子核对父账户版本/当前余额，可能 unchanged 或永久删除旧调整 |
| bill_list | after/limit/include_deleted/at_sequence 可选 | GET /finance/bills；plans/has_more/next_after |
| bill_periods | status/plan_id/日期/limit/after_date/after_id/at_sequence/at_today 可选 | GET /finance/bill-periods；periods/next/has_more/reference/bounds/examined |
| bill_period_get | 计划 id/month | GET /finance/bills/{id}/periods/{month}；period/plan/当前关联交易 |
| bill_create | W(0)、start_month/完整 terms/end_date | create_bill；每月计划，不自动入账 |
| bill_update | W、完整 terms/end_date | edit_bill；下月或更远首期生效，历史规则保留 |
| bill_confirm | W(账期 id/0)、C、plan_id/plan_version/month/account_version/完整 transaction | confirm_bill；到期/逾期，真实交易+永久处理事实两个完整快照 |
| bill_skip | W(账期 id/0)、C、plan_id/plan_version/month | skip_bill；永久跳过，不产生交易 |
| bill_end | W(计划)、C | end_bill；不可恢复，今天及以前待处理保留 |
| bill_delete | W(计划)、C | delete bill_plan；历史事实/真实交易保留 |

记账查询分页、完整每日合计、at_sequence/at_today 刷新要求、100000 候选限额和显式超限都直接保留。账户摘要没有服务端 at_sequence 参数，每页给出参考序号，调用方必须核对一致性并在变化时重读；不能把本页当完整清单。MCP 不暗中吞页或把页内数量伪装为全部总量。

不暴露设备发放/撤销、真实备份恢复、文件读取、SQL/Shell、任意 HTTP、系统管理；所有者通过明确实例的本机 CLI 撤销 ai-device-name。没有匿名写入、隐藏超级权限、额外账本、业务迁移或资料/邮件/密码库工具。将来若增加远程 Streamable HTTP，须另行确定目标客户端、TLS、部署和授权协议；现有设备 Bearer 不代表已经完成远程 MCP 的完整授权规范。

## 验证入口

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync mcp:: -- --nocapture
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

测试复用 tests/support 的私有目录、模拟设备、HTTP、SQL 和备份夹具。官方 SDK 客户端的实际 stdio 启动/发现/读写与独立 HTTP/持久化读回都包含在第一条命令；正式完整验收也会执行它们。故障仅在自建临时代理/SQL 夹具中模拟，无生产故障/改时入口。本轮时间、数量、具体证据和交付状态见[阶段 24 报告](24-mcp-delivery.md)。

Windows 启动桥接另可执行 `pwsh -File ./scripts/check-mcp-bridge.ps1`（PowerShell 7.3+，先正常构建）。探针只在私有 /tmp 目录生成假凭据和明确不可达的 127.0.0.1:1 配置，验证 Windows → wsl.exe → 正常二进制的协议流、20 个只读工具、离线结果及 EOF 退出；断言未创建数据库后精确清理，不读取或配置用户生产凭据。该桥接探针不代替官方 SDK 的业务全链路验收。
