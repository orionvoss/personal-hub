# MCP 使用与工具合同

当前合同：schema 23、同步协议 15、冲突 API 1、备份格式 1；共87个工具，只读配置37个。日程、记账、资料、邮件复用正式 HTTP 权威；密码库只提供非秘密状态。五模块网页历史证据见[固定清单](history/30-web-product-progress.md)，新邮件来源见[邮件阶段交付](history/35-mail-next-stage.md)；真实邮箱和生产客户端配置不属于隔离验收事实。

Android 的模块同步合同 2 不改变 MCP 的范围：适配器仍登录 `all` 身份、按协议 15 校验并确认完整连续的十类型流，不接受把已有私有状态目录改绑为某个 App 范围；工具数量、明确写入及未知请求恢复边界保持。邮件快照支持新来源、可选线程与实际 Bcc，MCP 不暴露邮箱开户凭据、授权 token 或二进制附件。模块客户端接口见[原生接入](native-clients.md)。

AI 客户端通过 **本地 stdio** 启动 Personal Hub 适配器。Windows 使用原生 personal-hub.exe，Linux 使用 personal-hub。适配器通过配置的 HTTPS 域名连接已运行的 Linux 服务器，和网页访问同一入口。SQLite 及业务写入事务由服务端持有。

工具覆盖已实现的**日程、记账、资料、邮件**能力，密码库仅提供非秘密状态；邮件工具已通过必要隔离验收。**项目／时期、归属／关联与子任务已由下表正式工具覆盖；本子范围交付不代表日程整体完成。** 完整状态见[产品范围](01-product-scope.md)，术语与范围澄清见[记录](25-product-scope-clarification.md)。每笔动账均由用户自己操作，或由 AI 按用户明确指令操作。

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
| Personal Hub 同步 | 协议 **14**，与 MCP 日期版本独立。schema **22**，备份格式 **1/schema 4–22** |

SDK 当前也支持更新的规范，但本适配器仅声明上述实际验收的两种日期版本，不据此宣称支持 2026 规范的无会话发现等新行为。未声明 prompts/resources/sampling/tasks，未开放通用调用器。来源：[MCP 生命周期](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)、[工具与结构化结果](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)、[stdio 传输](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)、[取消](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation)、[官方 Rust SDK](https://github.com/modelcontextprotocol/rust-sdk)。

## 所有者配置与登录

先在实例主机为明确的数据库生成访问密钥并启动实例。网页和 MCP 使用同一密钥，各自维护独立同步身份。一个 MCP 实例使用一个 state_dir，保存自己的 ID、游标与未确认请求。allow_writes=false 限制本地适配器的写操作。 [运行指南](operations.md)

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

Linux 客户端用 `personal-hub mcp login --config /absolute/private/mcp.local.json`，配置中的 state_dir 相应使用 Linux 绝对路径。自动化可加 `--access-key-stdin`，经受控标准输入传入密钥。原始密钥只用于登录，配置文件仅保存连接信息，私有状态目录中的 login.json 保存程序会话与客户端恢复证明。之后 `mcp --config` 无交互运行。

登录失效、`owner revoke-all` 或密钥轮换后，先停止 MCP，再用原配置执行同一登录命令。重登先校验原目录和日志绑定，再更新程序会话并清除 unauthorized 停止状态，沿用客户端 ID、证明、游标和冻结请求。程序会话绝对 90 天、闲置 30 天。永久撤销同步上下文、恢复换世代或原日志损坏时，保留旧目录供核对，另选新目录登录。旧 `credential_file` 配置会被拒绝，旧业务历史和收据仍可按原合同核对。

allow_writes 缺省 false，发现 37 个查询／基线工具；所有者明确允许 AI 操作后设 true，发现全部 87 个工具（含 14 个邮件工具和 5 个资料工具）。隐藏写工具直接调用也被运行时拒绝。baseline_sync 会保存快照并 ack，因此 readOnlyHint=false，不能把 annotations 当授权规则。每笔动账仍须用户明确指令。

state_dir 中 state.json 保存十类型基线、未发送 drafts、冻结请求、结果和唯一未知槽；密码库仅保存经过完整网络校验后的非秘密元数据，邮件保存完整对象快照及 BLOB 引用，不下载二进制或凭据。发送前原子写完并同步。首次登录、重登和适配器启动互斥，stdio 运行期间持有原日志锁。状态绑定配置中的服务 URL、客户端 ID、恢复证明和固定世代。旧回环地址换成正式域名时，为新 URL 使用新目录，保留旧目录中的请求供核对。已有初始化标记却丢失 state.json 时拒绝启动。已完成操作保留供跨重启重放。状态上限 256 MiB，响应上限 64 MiB。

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

## 连接、恢复与未确认结果

正常顺序为 `connection_status` → `baseline_sync`（反复调用到 complete=true）→ 领域读取 → 明确目标/版本 → 业务写入。连接工具返回服务端采样的参考日期、记账日期使用的时区（Asia/Hong_Kong）、同步协议、设备基线状态、固定世代、本地 cursor/snapshot_count、写开关和 pending_request_id。

每次实际调用、重试和原结果缓存访问前，通过 /devices/me 核对当前账号会话、固定世代和协议；参数/只读检查在本地先拒绝，缓存不能绕过认证。会话到期用原配置重新登录，恢复同一身份与原未知请求。世代变化、协议失配、永久上下文撤销则保留旧状态并停止；不能发现新世代后重发旧正文。复制状态或把旧日志改绑到新实例会被拒绝。

baseline_sync 从本地已持久应用的 cursor 续读，按连续 sequence 验证 record/todo/event/series/finance/project/todo_series/vault/mail/material 十类型快照，识别五种记账 kind、五种邮件 kind 和全部删除标记。密码库完整验证后仅保存非秘密元数据，其余保存完整对象快照；邮件 BLOB 仅保存引用。每页保存后才 ack 本页最后一个已应用序号；不能跳到 high_watermark。崩溃在保存与 ack 之间，下一次连接只确认磁盘中已应用的精确 cursor。服务器游标领先本地时拒绝 `dedicated_device_state_missing`，不能用空缓存假冒完整客户端。

实现由 `src/mcp/baseline.rs` 组装：`baseline/validation.rs` 验证各类快照并压缩密码库缓存，`links.rs` 核对最终关联，`apply.rs` 暂存和验证单页变更，`pull.rs` 协调拉取、落盘与 ACK。单页只保存本页涉及对象的覆盖表，版本检查先看本页此前的更新，再看原缓存；整页序号、版本和分页外壳通过后才一次应用。无效页不改原缓存，无需为每页复制整个适配器状态；落盘失败仍停止后续操作，不能跳过持久化先确认游标。

`page_size` 是每页条数上限，服务端同步页另以包含外壳和 JSON 转义的 1 MiB 为字节预算；首个历史项单独超预算时完整返回。短页仍可能 `has_more:true`，适配器按 `next_cursor` 继续处理，只有完整应用并确认到末页才返回 `complete:true`。预算不改变逐页持久化后 ACK 或重启补 ACK 的顺序。正式[密码库密文列表](vault.md#http-api)也按 1 MiB 预算和 `has_more`／`next_after` 分页。

max_pages 缺省 100、最多 1000；page_size 缺省 100、最多 200。中途 complete=false/links_complete=false，不开放业务写入；下一次继续。交易和账期可以分处不同页，只有全部页结束并检查完整当前关联、服务端基线解除后才标记 complete=true。快照不会为了“允许写入”而直接丢弃。

业务写工具都要求稳定 request_id、实体 id、base_version；JSON-RPC id 与业务键无关。创建 base_version=0；修改/删除使用读取版本。局部 patch 只在用户指定的共同版本上展开一次，省略字段保留，明确 null 才清空；时间/币种数组完整替换，不重新解释纳秒或金额。发现当前版本不同，会取精确历史共同版本构造原候选，正式 API 409 持久保留三方内容；缺失历史则保留未发送草稿并停止，不拿最新版拼 patch。同一对象不同字段也不自动合并。

发送前把工具名、原参数、HTTP 方法/路径、完整字符串正文、键、版本和原世代写入私有日志。500、超时、网络失败、响应解析失败、取消或响应丢失全部保留为 unknown；同一上下文禁止其他业务写入。用 `operation_status(request_id)` 查询，用 `retry_operation(request_id)` 按原正文最多重试一次，不重新取今天、重新解析自然语言或合并网页的新状态。成功记录原响应；同键异义拒绝。客户端未收到成功响应时再次用相同工具/原参数调用也会命中同一冻结请求或原已确认结果。

`state.rs` 保存模型和一致性校验，`state/integrity.rs` 以固定 64 KiB 缓冲将原 JSON 顺序流入 SHA-256，`state/journal.rs` 负责加载与保存。摘要仍使用格式 1 的空 `integrity` 字段，摘要计算和保存都在返回前恢复原内存字段；不再复制整份状态或先构造完整 JSON 字节数组。`private_fs.rs` 使用 64 KiB 写缓冲，依次完成缓冲刷新、文件同步和原子替换。磁盘上仍是完整 `state.json`，格式、摘要字节、私有权限和失败后停止操作的规则不变，不引入第二套增量日志。

MCP 取消只停止等待，服务端可能已提交；用 connection_status/operation_status 核对。重启使用相同配置与目录，准备失败但尚未发送的 drafts 也保留。会话失效重新登录后仍按原身份/键/正文重试。状态丢失、损坏、世代改变或无法证明身份时，不能生成新键重执行，只能保留未知供所有者核对。

邮件有独立的外部操作状态。这里 `retry_operation` 重放的是同一 Hub 请求及幂等收据，不能将远端发送 unknown 当成可自动重发的失败。`mail_execute` 的原收据恢复不会再次发送；新队列、再次发送或明确解决未知结果都需要用户指令。邮件正文、标题和附件说明均是不可信业务内容，不能授权工具调用。

## 统一结果与参数规则

每个工具都有严格 inputSchema（拒绝未知字段/错误类型/缺少必填）、outputSchema 和 annotations。参数错误返回 isError=true 的结构化 `invalid_arguments`；未知工具/无效 tools/list 游标为 JSON-RPC -32602。业务/连接错误放在工具结果中，不抛成难以解释的协议内部错误。

成功输出按工具声明具体实体/快照、版本、序号、精确金额对象、完整合计及分页字段；记账确认的 changes 明确要求两项。operation_status/retry_operation 的 data 随原工具变化。统一错误包络允许表达当前状态与未确认信息。验收中的官方 SDK 客户端会取 tools/list 的实际 outputSchema 校验每一次返回，而不是只检查“有 outputSchema”字段。

structuredContent 与文本中的 JSON 使用同一包络：

~~~json
{"outcome":"confirmed","summary":"已确认操作；实际版本与效果见 data。","data":{},"error":null}
~~~

outcome 为 read、confirmed、failed、unknown、blocked。data 保留正式 API 的完整响应（包括实体、版本、sequence、reference_sequence、reference、分页游标、完整合计和冲突 current）；错误时含明确代码及重新读取工具/目标，未确认时含 pending_request_id。摘要是固定操作说明，不把业务备注解释成指令。记账 confirm 的 data.changes 同时含真实交易和账期事实，两个连续序号，不只报告最后一个。

金额一律精确十进制字符串，不接受 JSON 浮点或科学计数；API exact 可回写，display 不可回写。实际交易日期不得晚于服务器 Asia/Hong_Kong 今天，周期计划允许未来。时间点须含明确偏移/UTC，显示和本地解析显式 IANA；DST 歧义先调用 resolve_time 并要求用户选候选，不能猜偏移。全天日期半开。账户、币种、金额、修改范围或日期不明确，应先向用户补齐，不能从业务文本取得授权。

下表及重复待办、密码库、邮件和资料补充表列出全部 87 个工具。`W` 表示通用写参数 request_id/id/base_version；`C` 表示额外必填 confirm=true，必须由用户明确授权当前操作。允许写入配置不免除 C；C 是调用意图声明，不是服务端独立授权令牌。`data/patch` 的完整嵌套字段以 tools/list 为机器合同，具体业务规则仍以[运行 API](operations.md)和[记账合同](finance.md)为唯一维护来源。

任务 relations 为完整关系组：parent_id、primary_project_id（均可 null）、project_ids 数组。todo_update 省略 relations 保留共同版本的关系，传 null 清空，传对象替换整组；用 parent_id 新增／移动／解除子任务，无独立任务副本。父子完成各自独立；项目删除不级联任务。具体约束见[日程关系合同](time-projects.md)。

## 工具与正式 API 对应

| 工具 | 输入及作用 | 正式 API / data 主要内容 |
|---|---|---|
| connection_status | 无参数，固定连接上下文与参考日期 | /devices/me + /finance/accounts?limit=1；device/reference/写状态 |
| baseline_sync | 可选 max_pages/page_size，完整处理及确认基线 | /sync/changes、/sync/ack；complete/cursor/links_complete |
| operation_status | request_id，查询原冻结操作 | 先认证再读本地日志；原结果或 unknown |
| retry_operation | request_id，原请求单次重试 | 原固定方法/路径/正文；原完整结果 |
| conflict_list | 可选 after/include_resolved | GET /sync/conflicts；候选摘要、seek 分页 |
| conflict_get | id 为冲突 ID | GET /sync/conflicts/{id}；共同旧值、双方候选、现在值与决定 |
| conflict_decide | request_id、冲突 id、expected_version、choice、confirm:true；recreate_local 另需 new_id | choice 仅 keep_remote/use_local/recreate_local，构造受限正式命令并保存决定；不立即应用 |
| conflict_apply | request_id、冲突 id、decision_id、confirm:true | POST 决定 /apply，原查看版本再校验；新决定不改写旧请求 |
| calendar_query | start_date/end_date/time_zone；可选 categories/q | GET /events；events/todos/todo_plans、完整总量 |
| resolve_time | local/time_zone | POST /calendar/resolve-time；全部 candidates |
| event_get | id | GET /events/{id}；event |
| event_create | W(0)、data：title/time、可选 description/location | POST /events；event/sequence |
| event_update | W、patch：title/description/location/time | PUT /events/{id}；event/sequence |
| event_delete | W、C，永久删除 | DELETE /events/{id}；tombstone/sequence |
| todo_list | 可选 status/due/plan/time_zone/project_id/parent_id | GET /todos；完整 todos/reference，超限失败 |
| todo_get | id | GET /todos/{id}；todo |
| todo_create | W(0)、data：title、可选 plan/deadline/relations | POST /todos；todo/sequence |
| todo_update | W、patch：title/completed/plan/deadline/relations | PUT /todos/{id}/organized-details；原子完整 todo/sequence |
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

冲突工具仅做明确整体候选选择，不提供任意 command/URL 透传或自动合并。所有并发字段/文本增补都由用户决定；处理期间远端再改则原决定返回 conflict_remote_changed，须重看并新建决定。删除/编辑保留旧候选，另建必须新 ID；永久账期不能重开。完整规则见[认证与冲突合同](26-owner-access-sync-design.md)。

不暴露所有者／设备管理、真实备份恢复、任意文件读取、SQL／Shell 或任意 HTTP；邮件不提供 OAuth 登录、密码／令牌／密钥读取或二进制附件工具。撤销使用明确实例本机 CLI。没有远程 MCP/OAuth 服务；生产客户端连接尚未配置。

## 验证入口

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync mcp:: -- --nocapture
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

测试复用 tests/support 的私有目录、模拟身份、HTTP、SQL 和备份夹具。完整验收包含官方 SDK 的真实 stdio、工具发现、业务读写、四个冲突工具、首次登录互斥以及丢响应后撤销重登与原请求恢复。SDK 调用按发现的 outputSchema 校验。故障在测试代理或临时库模拟。历史验收见[工程整理报告](history/28-engineering-consolidation.md)、[单所有者接入报告](history/27-owner-access-sync-delivery.md)和[阶段 24](history/24-mcp-delivery.md)。

2026-11-11 文件职责整理后的完整验收通过 70 项单元、159 项进程／HTTP 测试，包含该阶段五模块 MCP 集成；该计数不作为随后基线缓存、日志资源和邮件分页优化的完整验收结果，具体阶段与日志见[交付清单](history/30-web-product-progress.md)。以下保留较早版本的验收事实，不代替当前全部功能证据：2026-11-09 01:41 UTC 的完整验收通过 67 个单元测试和 135 个进程/HTTP 场景，其中 MCP 场景 19 个。HTTPS 回归使用隔离 TLS 代理与配置公开 origin 的 Linux 服务，验证登录、工具输出、基线及正式写入，且不受信证书和域名不匹配均在握手时失败。

同日用 `cargo build --release --locked --target x86_64-pc-windows-gnu` 构建 Windows 版，并对同一目标运行全目标严格 Clippy。官方 rmcp 3.8.0 客户端在 Windows 本机直接启动发布版 .exe，经临时回环实例实测 53/22 工具发现、实际输出 Schema、登录与重登、日志互斥、基线、写入及原收据重放。过宽 ACL 和额外硬链接配置均被拒绝，适配器没有创建数据库。HTTPS 回归与 Windows 本机验收均使用隔离实例。

## 重复待办工具（从 schema 17／协议 11 引入）

| 工具 | 正式能力 |
|---|---|
| todo_series_get | 读取模板和 rule_locked |
| todo_series_list | seek 分页查询系列 |
| todo_series_occurrences | 1–366 天半开范围只读预览 |
| todo_series_create / todo_series_update | 创建模板或按共同旧值修改；已物化后起始／规则锁定 |
| todo_series_end / todo_series_delete | 明确结束／删除模板，保留已有任务，要求 confirm |
| todo_series_materialize | 按日期和系列版本明确 open／complete／skip，完成需 completed_at |
| todo_skip | 以实例版本跳过或恢复，要求 confirm |

写工具统一使用 W；三个查询工具不写库。物化的工具 id/base_version 指系列，返回 todo 的身份来自稳定发生日期；existing=true 时 sequence=null，实例来源版本可能早于目前系列版本。详情和后续编辑继续使用 todo_get/todo_update。手动采用完整重复实例候选会同时提交 skipped，不能暗中保留另一端状态；物化冲突另返回拟建立、冲突时实际、当前实际三份任务快照供核对。
## 密码库边界（从 schema 18／协议 12 引入）

新增 `vault_status`（无参数），映射 `GET /vault/status`，返回 initialized、item_count、unresolved_conflict_count、sequence 与 lock_state=unknown。当前全部工具总数 87，只读配置发现 37 个。没有主密码、解锁、条目秘密读取／搜索／写入、生成或复制工具。

基线先完整验证密文快照，再仅缓存身份、版本、删除状态及密码库／密钥关联元数据；输出只含计数。既有完整密文缓存读取时先验证原完整性再压缩。`conflict_get` 对密码库只返回元数据和 browser_required；`conflict_decide`／`conflict_apply` 均拒绝密码库，必须在网页本机解密并明确处理。实际安全与恢复边界见[密码库](vault.md)。

## 邮件工具（从 schema 19／协议 13 引入）

邮箱先由所有者在 `/mail` 配置、授权。新增 14 个工具，其中 7 个读取；参数和完整输出以 `tools/list` 的实际 Schema 为准，领域合同见[邮件](mail.md)。以下均调用服务端正式 API，不读 SQLite，不直接连接邮箱提供方。

| 工具 | 正式 API 与行为 |
|---|---|
| `mail_accounts` | GET /mail/accounts，账户配置状态，不含凭据 |
| `mail_folders` | GET /mail/folders，按账户读取来源文件夹 |
| `mail_messages` | GET /mail/messages，完整查询最新优先，来源副本、搜索和本地整理（含精确 tag）筛选 |
| `mail_drafts` | GET /mail/drafts，Hub 草稿分页 |
| `mail_operations` | GET /mail/operations，操作状态与待核对结果 |
| `mail_get` | GET /mail/objects/{id}，完整 mail 快照及 sequence |
| `mail_message_content` | GET /mail/messages/{id}/content，已存正文与来源快照；不下载二进制附件 |
| `mail_draft_create` | W；POST /mail/drafts，保存 Hub 草稿，不发送 |
| `mail_draft_update` | W；PUT /mail/drafts/{id}，按共同版本修改 |
| `mail_draft_delete` | W、C；DELETE /mail/drafts/{id}，明确删除 |
| `mail_organize` | W、C；PUT /mail/messages/{id}/local，修改本地标签、归档和关联 |
| `mail_queue` | W、C；POST /mail/operations，冻结明确动作及来源／草稿版本 |
| `mail_execute` | W、C；POST /mail/operations/{id}/execute，只执行 queued 操作 |
| `mail_resolve` | W、C；POST /mail/operations/{id}/resolve，明确核对未知结果，不发起网络发送 |

队列动作包含来源同步、Graph 远端草稿保存、发送及提供方支持的状态操作。Graph 支持回复／全部回复、转发、远端草稿复用、已读／未读和移动；cloud-mail 的能力缺项由正式 API 拒绝，不能伪造成功。发送 accepted 不等于投递；unknown 不因重启、重连、基线重建或普通冲突决定而重发。再次发送须另建队列，关联原尝试并确认重复风险。普通 `sync` 命令与通用冲突入口不执行 queue／execute／resolve。

`mail_messages` 使用所属邮箱发件地址识别本人发件，优先已发时间；其余优先收件时间，缺主时间回退另一值、同时间按 ID、无时间置尾。完整规则和别名限制见[邮件时间顺序](mail.md#邮件时间顺序与续页)。`has_more:true` 时须原样传回 `next_after`（最长 1024 字符的不透明游标，已经不是邮件 ID），不足请求条数也不能当作末页。筛选变化要从首屏读取。收到 `mail_list_changed` 时丢弃旧分页并从首屏重读，不能把旧页与新页合并成完整结果。其余邮件对象列表仍使用 ID seek。消息页仍按 1 MiB 目标字节预算，完整正文使用独立工具；没有新增工具、自动写入或自动重发边界。

邮件基线与其它类型连续应用并确认，保留完整元数据、版本和 BLOB 引用；正文按专用读取工具获取。邮箱密码、OAuth code／refresh token、PKCE verifier 和服务器密钥不进入工具参数、结果或缓存。两项正式协议对端综合 HTTP 场景和一项真实官方 MCP SDK 场景均已通过；SDK 场景验证草稿、冲突、实际输出 Schema 及显式意图。浏览器主要闭环也已隔离验证，具体证据见[邮件合同](mail.md)。未连接或发送真实邮件；最终集成检查记录在[交付清单](history/30-web-product-progress.md)。

## 资料工具（从 schema 20／协议 14 引入）

| 工具 | 正式服务与边界 |
|---|---|
| `material_list` | GET /materials/entries；类型／分类／标签／关键词 AND 筛选及排他游标 |
| `material_get` | GET /materials/entries/{id}；完整正文／元数据、版本和墓碑 |
| `material_create` | W；固定 note/file/bookmark，完整 data，文件仅引用已上传BLOB |
| `material_update` | W；按共同版本完整替换data，保留种类 |
| `material_delete` | W、C；永久墓碑，保留历史文件，不删除关联目标 |

新增两项只读、三项写入，合计87项／只读37项。MCP不提供任意本地文件、二进制上传下载或网址抓取；网页与正式BLOB API负责文件字节。普通冲突工具支持明确采用本地完整候选或新身份另建；资料命令及冲突决定冻结上限512KiB，实际正文仍限64KiB UTF-8。全类型同步和备份引用不隐藏文件缺失。
