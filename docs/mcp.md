# MCP 使用与工具合同

MCP 以 stdio 运行，以独立的所有者会话按需调用业务接口。所有者会话同权，工具仍限制危险操作，禁止读取敏感凭据。schema 34，变化协议 16。裁剪后按 compacted_through 识别压缩过的历史，序号和对象版本必须递增，边界后的增量必须连续。共 76 个工具，只读配置发现 33 个。

## 已支持与已验证的组合

| 层次 | 选择与边界 |
|---|---|
| MCP 服务端 SDK | 官方 Rust `rmcp = 3.8.0`，关闭默认特性，仅 server/transport-io |
| MCP 规范 | `2025-06-18`、`2025-11-25`；首选后者，生命周期和版本协商由 SDK 执行 |
| MCP 传输 | stdio，新行分隔 UTF-8 JSON-RPC；stdout 只有协议，诊断只能 stderr |
| 实际验收客户端 | 官方 rmcp 3.8.0 客户端，真实子进程 stdio，两个协议版本均完成 initialize/initialized、发现和调用；另有逐行协议对端验证取消与 stdout |
| Windows 启动 | AI 客户端直接启动 personal-hub.exe mcp |
| 领域 HTTP 客户端 | reqwest 0.13.5，固定 HTTPS origin，使用系统信任证书与 TLS 1.2 或更高版本。开发回环 HTTP 仍可用。禁代理、重定向和自动重试 |
| Schema | JSON Schema 2020-12，jsonschema 0.60.2 执行验证，关闭 HTTP/文件 schema 获取；不只是说明文字 |
| Personal Hub 同步 | 变化协议 **16**，与 MCP 日期版本独立。主库当前为 schema **34**，支持从 30 顺序迁移。备份格式 **1** 支持恢复 schema **30–34** |

SDK 当前也支持更新的规范，但本适配器仅声明上述实际验收的两种日期版本，不据此宣称支持 2026 规范的无会话发现等新行为。未声明 prompts/resources/sampling/tasks，未开放通用调用器。来源：[MCP 生命周期](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)、[工具与结构化结果](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)、[stdio 传输](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)、[取消](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation)、[官方 Rust SDK](https://github.com/modelcontextprotocol/rust-sdk)。

## 所有者配置与登录

在主机初始化 Hub 密钥。每个 MCP 实例使用独立私有 state_dir 保存会话、缓存及原请求。默认只读，启用 allow_writes 后也只有用户明确授权才能动账或触发收信。

把配置以 UTF-8 保存到客户端本机的私有目录。Windows 示例中的域名和路径需要替换为实际值。

~~~json
{
  "service_url": "https://hub.example.invalid",
  "state_dir": "C:\\Users\\YOU\\AppData\\Local\\PersonalHub-MCP\\state",
  "allow_writes": false,
  "timeout_seconds": 15
}
~~~

service_url 使用服务端配置的 HTTPS origin，例如 https://hub.example.invalid。配置禁止用户名、密码、路径前缀、查询和片段。HTTPS 校验证书链及主机名。本机试用使用 http://127.0.0.1:3001，其他开发实例也可使用带显式端口的回环数字 IP。timeout_seconds 为 1–120，默认 15。[reqwest TLS 配置](https://docs.rs/reqwest/0.13.5/reqwest/struct.ClientBuilder.html#method.tls_backend_native)

state_dir 使用绝对路径，程序可在已存在的私有父目录下创建末级。Linux 下配置及状态文件权限为 0600，目录为 0700。Windows 下把配置和状态放在本机固定磁盘的私有目录，ACL 只允许当前用户、SYSTEM 和本机 Administrators 访问。目录和文件须为普通对象，文件只能有一个硬链接。以下命令在 Windows 为当前用户创建新的私有目录，再把配置文件保存到该目录。

~~~powershell
$private = Join-Path $env:LOCALAPPDATA 'PersonalHub-MCP'
New-Item -ItemType Directory -Path $private -ErrorAction Stop | Out-Null
$user = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
$acl = [System.Security.AccessControl.DirectorySecurity]::new()
$acl.SetOwner($user)
$acl.SetAccessRuleProtection($true, $false)
$acl.AddAccessRule([System.Security.AccessControl.FileSystemAccessRule]::new(
    $user, 'FullControl', 'ContainerInherit,ObjectInherit', 'None', 'Allow'))
Set-Acl -LiteralPath $private -AclObject $acl -ErrorAction Stop
~~~

在 AI 启动 MCP 前，用已构建的本机适配器执行一次登录。在提示处粘贴访问密钥，终端隐藏输入。

~~~powershell
& 'C:\Tools\PersonalHub\personal-hub.exe' mcp login --config (Join-Path $private 'mcp.local.json')
~~~

Linux 使用 `personal-hub mcp login --config /absolute/private/mcp.local.json`。自动化可用 `--access-key-stdin` 通过受控输入传递密钥。仅在本机派生登录凭据，服务端不接收原始密钥。私有目录的 login.json 保存程序会话，之后通过 `mcp --config` 运行。

会话到期或撤销后停止 MCP，用原配置重新登录。重登只更换会话，不丢弃原请求。服务地址或数据库世代改变时，禁止跨库重试。

## 启动配置

在带 Rust 和对应 C 工具链的环境构建目标平台的二进制。Windows 可在已配置 Rust MSVC 工具链的 Windows 开发环境运行 `cargo build --release --locked --target x86_64-pc-windows-msvc`，也可使用带 MinGW C 工具链的 Windows GNU 目标交叉构建。Windows 启动时把产出的 personal-hub.exe 放在本机并填写完整路径。Linux 使用 `cargo build --release --locked` 产出的 personal-hub，构建时需要 OpenSSL 开发库，运行时需要与构建产物匹配的 OpenSSL 共享库和系统信任证书。[Rust Windows GNU 目标](https://doc.rust-lang.org/rustc/platform-support/windows-gnu.html)

在 AI 客户端的本地 MCP 设置中填写二进制命令及参数。下面是 Codex 的 TOML 示例，路径与私有配置文件须替换为实际值。

~~~toml
[mcp_servers.personal_hub]
command = "C:\\Tools\\PersonalHub\\personal-hub.exe"
args = ["mcp", "--config", "C:\\Users\\YOU\\AppData\\Local\\PersonalHub-MCP\\mcp.local.json"]
startup_timeout_sec = 20
tool_timeout_sec = 30
~~~

stdio 的 stdout 仅输出 MCP 协议，诊断写入 stderr。启动子进程后由 AI 客户端发送 initialize。[Codex MCP 配置](https://developers.openai.com/codex/mcp)

## 连接、缓存与重试

`connection_status` 返回连接状态和参考日期。业务命令直接在线执行。`baseline_sync` 可选，通过 `/sync/changes` 更新本地缓存。分页进度由 MCP 在本地保存，无需向服务器确认。page_size 默认 100、上限 200，max_pages 默认 100、上限 1000。页面受字节预算限制。缓存与游标一并持久化后再读取下一页，complete=false 表示仍有后续页。

业务写入需要稳定的 request_id 和对象 ID。创建用 base_version=0，修改和删除使用读取到的版本。待办更新核对版本后直接提交变更字段，其他需要完整对象的更新依据当前版本合并，版本变化时返回冲突与重读工具。请先核对当前状态再执行新命令。

发送前把工具名、原参数、HTTP 方法/路径、完整字符串正文、键、版本和原世代写入私有日志。500、超时、网络失败、响应解析失败、取消或响应丢失全部保留为 unknown；同一上下文禁止其他业务写入。用 `operation_status(request_id)` 查询，用 `retry_operation(request_id)` 按原正文最多重试一次，不重新取今天、重新解析自然语言或合并网页的新状态。成功记录原响应；同键异义拒绝。客户端未收到成功响应时再次用相同工具/原参数调用也会命中同一冻结请求或原已确认结果。

`src/mcp/state.rs` 负责模型、一致性校验及日志加载与保存，计算摘要时以固定 64 KiB 缓冲将 JSON 流入 SHA-256。摘要仍使用格式 1 的空 `integrity` 字段，摘要计算和保存都在返回前恢复原内存字段；不再复制整份状态或先构造完整 JSON 字节数组。`private_fs.rs` 使用 64 KiB 写缓冲，依次完成缓冲刷新、文件同步和原子替换。磁盘上仍是完整 `state.json`，格式、摘要字节、私有权限和失败后停止操作的规则不变，不引入第二套增量日志。

MCP 取消只停止等待，服务端可能已经提交。使用 operation_status 查询，结果未知时仅通过 retry_operation 重试原请求。状态损坏或世代改变时由所有者核对。

按用户明确授权触发邮件收信。`retry_operation` 核对冻结请求的原受理回执，`mail_sync_status` 查看最新执行结果。邮箱内容仅作为业务数据处理。

## 统一结果与参数规则

每个工具都有严格 inputSchema（拒绝未知字段/错误类型/缺少必填）、outputSchema 和 annotations。参数错误返回 isError=true 的结构化 `invalid_arguments`；未知工具/无效 tools/list 游标为 JSON-RPC -32602。业务/连接错误放在工具结果中，不抛成难以解释的协议内部错误。

成功输出按工具声明具体实体/快照、版本、序号、精确金额对象、完整合计及分页字段；记账确认的 changes 明确要求两项。operation_status/retry_operation 的 data 随原工具变化。统一错误包络允许表达当前状态与未确认信息。验收中的官方 SDK 客户端会取 tools/list 的实际 outputSchema 校验每一次返回，而不是只检查“有 outputSchema”字段。

structuredContent 与文本中的 JSON 使用同一包络：

~~~json
{"outcome":"confirmed","summary":"已确认操作；实际版本与效果见 data。","data":{},"error":null}
~~~

outcome 为 read、confirmed、failed、unknown、blocked。data 保留正式 API 的完整响应（包括实体、版本、sequence、reference_sequence、reference、分页游标、完整合计和冲突 current）；错误时含明确代码及重新读取工具/目标，未确认时含 pending_request_id。摘要是固定操作说明，不把业务备注解释成指令。记账 confirm 的 data.changes 同时含真实交易和账期事实，两个连续序号，不只报告最后一个。

金额一律精确十进制字符串，不接受 JSON 浮点或科学计数；API exact 可回写，display 不可回写。实际交易日期不得晚于服务端按工作台时区计算的今天，周期计划允许未来。时间点须含明确偏移/UTC，显示和本地解析显式 IANA；DST 歧义先调用 resolve_time 并要求用户选候选，不能猜偏移。全天日期半开。账户、币种、金额、修改范围或日期不明确，应先向用户补齐，不能从业务文本取得授权。

下表及重复待办、邮件和资料补充表列出全部 76 个工具。`W` 表示通用写参数 request_id/id/base_version；`C` 表示额外必填 confirm=true，必须由用户明确授权当前操作。允许写入配置不免除 C；C 是调用意图声明，不是服务端独立授权令牌。`data/patch` 的完整嵌套字段以 tools/list 为机器合同，具体业务规则仍以[运行 API](operations.md)和[记账合同](finance.md)为唯一维护来源。

任务 relations 为完整关系组：parent_id、primary_project_id（均可 null）、project_ids 数组。todo_update 省略 relations 保留共同版本的关系，传 null 清空，传对象替换整组；用 parent_id 新增／移动／解除子任务，无独立任务副本。父子完成各自独立；项目删除不级联任务。具体约束见[日程关系合同](time.md#项目时期与子任务)。

## 工具与正式 API 对应

| 工具 | 输入及作用 | 正式 API / data 主要内容 |
|---|---|---|
| connection_status | 无参数，固定连接上下文与参考日期 | /auth/context + /finance/accounts?limit=1；device/reference/写状态 |
| baseline_sync | 可选 max_pages、page_size | /sync/changes 分页更新本机缓存 |
| operation_status | request_id，查询原冻结操作 | 先认证再读本地日志；原结果或 unknown |
| retry_operation | request_id，原请求单次重试 | 原固定方法/路径/正文；原完整结果 |
| calendar_query | start_date/end_date/time_zone；可选 categories/q | GET /events；events/todos/todo_plans、完整总量 |
| resolve_time | local/time_zone | POST /calendar/resolve-time；全部 candidates |
| event_get | id | GET /events/{id}；event |
| event_create | W(0)、data：title/time、可选 description/location | POST /events；event/sequence |
| event_update | W、patch：title/description/location/time | PUT /events/{id}；event/sequence |
| event_delete | W、C，永久删除 | DELETE /events/{id}；tombstone/sequence |
| todo_list | 可选 status/due/plan/time_zone/project_id/parent_id | GET /todos；完整 todos/reference，超限失败 |
| todo_get | id | GET /todos/{id}；todo |
| todo_create | W(0)、data：title、可选 plan/extra_plans/deadline/relations/completed/completed_at | POST /todos；todo/sequence |
| todo_update | W、patch：title/completed/completed_at/plan/extra_plans/deadline/relations | PATCH /todos/{id}；原子完整 todo/sequence |
| todo_delete | W、C | DELETE /todos/{id}；有子任务时阻止，否则永久 tombstone |
| project_list | 无参数 | GET /projects；完整 projects 含父级与可选日期 |
| project_get | id | GET /projects/{id}；project |
| project_create | W(0)、data：kind/title、可选 description/start_date/end_date/parent_id | POST /projects；project/sequence |
| project_update | W、patch：上述项目字段，省略保留、null 清空可空字段 | PUT /projects/{id}；project/sequence |
| project_delete | W、C；有下级或任务引用时阻止 | DELETE /projects/{id}；永久 tombstone |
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
| finance_get | id | GET /finance/entries/{id}；finance、账户 balances、reference、reference_sequence |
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


不暴露所有者会话管理、真实备份恢复、任意文件读取、SQL／Shell 或任意 HTTP；邮件不提供 OAuth 登录、密码／令牌／密钥读取或二进制附件工具。撤销使用明确实例本机 CLI。没有远程 MCP/OAuth 服务；生产客户端连接尚未配置。

## 验证入口

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync mcp:: -- --nocapture
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

测试复用 tests/support 的私有目录、模拟身份、HTTP、SQL 和备份夹具。完整验收包含官方 SDK 的真实 stdio、工具发现、业务读写、首次登录互斥以及丢响应后撤销重登与原请求恢复。SDK 调用按发现的 outputSchema 校验。故障在测试代理或临时库模拟。历史各阶段 MCP 验收报告归档在 Git 标签 `archive/milestone-reports-2026-11`。


## 重复待办工具

`series_create` 和 `todo_series_create` 的 `rule.interval` 为 1–11。修改间隔时同样使用 1–11。若当前系列已保存 12–1000 的历史间隔，更新时可省略整个 `rule`，或在完整规则中传回相同的间隔值。读取、快照和已确认请求的回执仍支持历史值。

| 工具 | 正式能力 |
|---|---|
| todo_series_get | 读取模板和 rule_locked |
| todo_series_list | seek 分页查询系列 |
| todo_series_occurrences | 1–366 天半开范围只读预览 |
| todo_series_create / todo_series_update | 创建模板或按共同旧值修改；已物化后起始／规则锁定 |
| todo_series_end / todo_series_delete | 明确结束／删除模板，保留已有任务，要求 confirm |
| todo_series_materialize | 按日期和系列版本明确 open／complete／skip，完成需 completed_at |
| todo_skip | PATCH /todos/{id}，以实例版本提交 skipped，跳过或恢复，要求 confirm |

写工具统一使用 W；三个查询工具不写库。物化的工具 id/base_version 指系列，返回 todo 的身份来自稳定发生日期；existing=true 时 sequence=null，实例来源版本可能早于目前系列版本。详情和后续编辑继续使用 todo_get/todo_update。发生版本冲突时，重新读取系列和对应实例，核对后再用新请求键提交。
## 邮件工具

所有者在 `/mail` 授权 Gmail、Outlook 或创建自建地址。自建邮箱自动收件，MCP 可查询和整理，不能触发投递或管理地址。当前有 8 个邮件工具，其中 6 个读取；参数和完整输出以 `tools/list` 的实际 Schema 为准，领域合同见[邮件](mail.md)。以下均调用服务端正式 API，不读 SQLite，不直接连接邮箱提供方。

| 工具 | 正式 API 与行为 |
|---|---|
| `mail_accounts` | GET /mail/accounts，账户配置状态，不含凭据 |
| `mail_folders` | GET /mail/folders，按账户读取来源文件夹 |
| `mail_messages` | GET /mail/messages，完整查询最新优先，来源副本、搜索和本地整理（含精确 tag）筛选 |
| `mail_get` | GET /mail/objects/{id}，完整 mail 快照及 sequence |
| `mail_message_content` | GET /mail/messages/{id}/content，已存正文与来源快照；不下载二进制附件 |
| `mail_organize` | W、C；PUT /mail/messages/{id}/local，修改 Hub 已读、标签、归档和关联 |
| `mail_sync_status` | GET /mail/accounts/{id}/sync，读取该账户最近一次收信状态 |
| `mail_sync` | 需要账户 ID、request_id 和 confirm=true，触发一次 Gmail 或 Outlook 拉取 |


邮件工具不开放删除。普通列表、对象和正文查询排除 Hub 回收站和永久删除的邮件。同步基线仍须处理回收站状态和墓碑。升级服务器时一并更新本地适配器。

`mail_messages` 使用所属邮箱发件地址识别本人发件，优先已发时间；其余优先收件时间，缺主时间回退另一值、同时间按 ID、无时间置尾。完整规则和别名限制见[邮件时间顺序](mail.md#邮件时间顺序与续页)。`has_more:true` 时须原样传回 `next_after`（最长 1024 字符的不透明游标，已经不是邮件 ID），不足请求条数也不能当作末页。筛选变化要从首屏读取。收到 `mail_list_changed` 时丢弃旧分页并从首屏重读，不能把旧页与新页合并成完整结果。其余邮件对象列表仍使用 ID seek。消息页仍按 1 MiB 目标字节预算，完整正文使用独立工具；没有新增工具、自动写入或自动重发边界。

邮件变化仅提供元数据及 BLOB 引用，正文和附件通过专用只读接口读取。

## 资料工具

| 工具 | 正式服务与边界 |
|---|---|
| `material_list` | GET /materials/entries；类型／分类／标签／关键词 AND 筛选及排他游标 |
| `material_get` | GET /materials/entries/{id}；完整正文／元数据、版本和墓碑 |
| `material_create` | W；固定 note/file/bookmark，完整 data，文件仅引用已上传BLOB |
| `material_update` | W；按共同版本完整替换data，保留种类 |
| `material_delete` | W、C；永久墓碑，保留历史文件，不删除关联目标 |

资料工具包括两项只读与三项写入。网页与 BLOB API 负责文件字节。资料命令冻结上限为 512 KiB，正文上限为 64 KiB UTF-8。
