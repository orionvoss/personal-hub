# 单所有者认证与同步冲突合同

当前合同。用户已确认使用账号密码登录并停用旧版凭据文件登录。同一对象的所有并发修改保留候选，由所有者手动确认。初次交付与本阶段实测分别见[接入报告](27-owner-access-sync-delivery.md)和[工程整理报告](28-engineering-consolidation.md)。

## 范围与决策

系统始终只有一个所有者。所有网页、设备和 AI 操作同一份逻辑数据，不注册、不引入角色或用户隔离。访问认证保护外部访问；同步身份保存每端进度和幂等空间，两者独立。

| 事项 | 已确认要求与本轮实现 | 建议或尚待决定 |
|---|---|---|
| 部署 | 本轮使用隔离回环实例，没有生产地址/TLS/公网配置 | 用户表示尚未进入部署阶段，未来再定入口与代理 |
| 初始化、登录 | 明确数据库的本机 CLI 初始化唯一账号密码；网页登录并保持 Cookie 会话 | 无注册或匿名 HTTP 初始化 |
| MCP | mcp login 用同一账号密码；自动保存程序会话，以后 stdio 无交互运行 | 不需要网页批准、设备码或手工分发文件 |
| 旧接入 | 移除 device add、旧 Bearer、credential_file；明确拒绝旧登录 | 用户明确不要求兼容，不是后台换名隐藏旧文件 |
| 独立新增 | A、B 后甲新增 C、乙新增 D，保留 A、B、C、D | 实体和操作 ID 发送前稳定，不全库覆盖 |
| 不同对象修改 | 均经正式领域 API，保留两项；引用/余额等约束仍执行 | 约束冲突明确失败，不静默丢增量 |
| 同对象不同字段 | 保留共同旧值、本地候选、冲突时远端及最新远端，手动决定 | 不自动组合“安全字段” |
| 同字段/文本增补 | 双方追加也人工决定；不按长度、时间或设备选择，不拼字符串 | 没有自动文本合并或默认顺序 |
| 删除/修改 | 显式 tombstone 永久保留，列表缺项不等于删除，候选单独保存 | 保留已删内容须明确新建新 ID |
| 处理期间再变化 | 决定固定查看时 expected_version，应用前再校验 | 再冲突须重看并新建决定，不换最新版强写 |
| 基准/历史/状态缺失 | 停止猜测，候选仍可核对 | 恢复原状态/完整基线，或导出后明确另建内容 |

交付对象是服务端、现有在线网页、本地 MCP、两个持久化隔离模拟端。没有正式离线客户端、完整离线编辑界面或通用离线队列。项目/子任务仍属日程既定未完成范围；本阶段不扩展其他业务模块。

## 认证与同步身份

owner init 只接受显式 PERSONAL_HUB_DB_PATH，不允许公网抢先初始化。密码从隐藏终端或 --password-stdin 读取，12–1024 UTF-8 字节；账号最多 64 字节。密码不进参数、日志或配置，服务端仅保存随机 16 字节 salt 和 Argon2id v19 验证值，固定 19 MiB、2 次、并行度 1、输出 32 字节。

POST /auth/login 检查 Origin 和显式登录标记后建立随机会话。网页 Cookie 为 HttpOnly、SameSite=Strict、Path=/，绝对 30 天、闲置 7 天。显式 HTTPS PUBLIC_ORIGIN 启用 __Host- 与 Secure。GET /auth/session 返回状态及绑定 CSRF。网页业务请求验证会话、绑定的 CSRF 和 Fetch Metadata，拒绝重复或混合 Cookie/Bearer，接口不开放 CORS。登录限制为持久的全局每分钟 30 次尝试和两个并发哈希槽。错误账号也执行哈希，请求取消后由仍在运行的哈希任务持有槽位。

后端只允许回环监听。TLS 代理以 PERSONAL_HUB_PUBLIC_ORIGIN 配置的域名转发请求，服务端使用显式配置核对 origin。网页与本地 MCP 使用同一个 HTTPS 入口，适配器对程序登录也发送该 origin。部署模板见[运行指南](operations.md)。

退出立即撤销当前会话。owner reset-password / revoke-all 撤销旧会话，缓存与重试也先重新认证。重新登录恢复原同步身份，不重置游标、幂等空间或未知请求。device revoke <client-id> 永久撤销指定上下文及直接会话，不删历史；原未知请求须保留核对，不能换新身份重发。

网页 Cookie 跨页面保持；后台 /auth/client 为日程、记账分别管理 ID 与随机恢复证明，各有独立 cursor 和未确认槽。恢复证明本身不能读取业务，必须先验证所有者会话。Web Locks 防止两个标签争用同一页面上下文。

MCP 的 mcp login 自动创建独立上下文及程序会话，绝对 90 天、闲置 30 天。state_dir/login.json 是程序自动维护的私有运行状态，不存账号密码，不由用户逐设备分发/选择；普通重登保留原 ID 和日志。每个 MCP 实例使用独立 state_dir，不复制网页身份。详见[MCP 合同](mcp.md)。

## 状态归属和持久顺序

| 状态 | 服务端 | 当前客户端 |
|---|---|---|
| 业务权威、版本、删除、规则 | 原领域表及正式事务 | 只读快照，不可任意回写为第二份权威 |
| 最后共同版本 B | 从完整 sync_changes 精确按实体/版本重建；0 表示不存在 | 模拟端每个本地操作分别保存基准；MCP 取精确历史版本，网页保留编辑版本 |
| 本地未上传 L | 确定冲突后保存候选 | 模拟端持久脏项；MCP 保留未发送 drafts；网页保存实际提交请求，未点击保存的表单不是离线队列 |
| 远端 R | 全类型连续变更流 | 与本地脏项分开；每页完整校验、持久保存后 ack |
| 冲突候选 | sync_conflicts 保存 B/L/冲突时 R/原命令/原因/世代 | 网页/MCP 可重新读取，关页、断网、重启不丢失 |
| 处理决定 | sync_decisions 保存完整决定、查看版本及结果 | 保存决定与 apply 都先冻结到本地，再发送 |
| 已发送、结果未知 | 原收据与结果 | 冻结客户端、request_id、实体 ID、base_version、世代、完整正文，只核对或原样重试 |
| 已应用并确认位置 | 逐客户端 cursor 与 baseline | 只确认完整保存的 next_cursor，不跳 high_watermark，跨页关联齐全后才完成 |

网页 IndexedDB 保存日程和记账各自的上下文、已应用快照和一个未确认槽。页面在开始保存原请求前取得写入锁，持久保存后发送。可核对的成功回执或明确拒绝才会清除未确认槽。刷新、切换、退出后原请求可用原同步身份核对和重试。MCP 明确区分未发送草稿与已发送未知。

恢复时，网页先持久保存整页及 next_cursor，再确认这一页。确认结果未知时先对照服务端游标，补确认已保存的精确位置后续读。最后一页先核对跨页关联再保存和确认。浏览器本地格式 1 增加可选的 `baselinePending` 标记，区分中间页和最终页。服务端达到恢复水位后，浏览器在最后一页完成前仍锁定写入。旧上下文没有该标记时按现有游标、门禁和快照关联检查接入。

世代改变、上下文失效或状态损坏时不自动换身份继续。网页“重新接入此页面”先验证登录，原子归档旧上下文和请求，再建立新上下文；“导出保留操作供核对”仅下载本机 JSON。旧操作不会在新身份下重放。MCP 世代/状态变化须保留原目录核对后另选新目录；普通会话到期则使用原目录登录。

## 手动冲突接口

业务 409 保持原错误与收据形状，同时在同一事务保存候选。冲突 ID 由原客户端、类型、request_id 确定，重试不重复。所有客户端可查看同一所有者的候选；决定归提交它的独立同步身份。

| 接口 | 职责 |
|---|---|
| GET /sync/conflicts?after=...&include_resolved=false | ID seek，每页 50，has_more/next_after，conflict_api_version=1 |
| GET /sync/conflicts/{id} | B/L/冲突时 R/现在 R、base_available、全部决定和结果 |
| POST /sync/conflicts/{id}/decision | decision_id、expected_version、action、confirm:true；submit/recreate 另带严格完整 command |
| POST /sync/conflicts/{id}/apply | 仅 decision_id，重验身份/世代/基线/查看版本，再走正式领域命令 |
| GET /sync/history/{type}/{id}?version=N | 经认证的精确历史；版本 0 为空，正版本缺失返回 404 common_base_unavailable，不用最新版冒充基准 |

action 仅 keep_remote、submit、recreate。keep_remote 明确保留远端并关闭候选，不新增业务历史；submit 用新 request_id、原实体与查看版本；recreate 只允许原实体已删，须新 ID、base_version=0，执行正式创建规则。决定 ID 不得等于原冲突请求 ID，同键异义拒绝。保存决定不等于应用；结果持久重放。无任意 URL/SQL/通用副本写入。

网页逐项手动选择支持待办、单次事件、账户、普通交易；每个不同部分无默认项。时间/时区、完整计划、账户币种配置、交易类型/日期/双端/金额成组选择，再经领域验证。文本只能整体选择，需新文字时经正式编辑明确修改。复杂系列/计划/调整/账期显示共同基准及明确操作，支持完整候选或保留远端，不构造通用字段拼接。MCP 四个冲突工具仅允许整体候选、保留远端和明确另建；部分内容可用现有正式工具另作明确操作，旧冲突仍须明确关闭。

“本地候选”由保存的正式操作表达；待办的局部原操作会展开为该候选的完整详情，系列/计划/调整/账期仍执行原操作的保留与关联规则。自动另建不能省掉已完成待办的完成状态、系列例外、账户身份或复杂操作；这些情况明确拒绝快捷另建，保留全部候选，须按正常业务入口逐项新建/核对后再决定关闭。永久删除合同不会因此放宽。

bill_period 永久处理事实不得改写或重开；确认/跳过竞争保留首次事实与候选，不能产生第二笔交易。最后应用若版本不符，持久返回 conflict_remote_changed；原决定保持失败结果，必须重看并新建决定。共同基准不可用时禁止 submit/recreate；候选可查看、导出核对或明确保留远端。网络/500/取消/丢响应是未知，不等于确定失败。

## 迁移和兼容边界

追加原子迁移 13，增加唯一所有者、会话、限制、候选和决定；迁移 1–12、业务请求/收据字节、全局序号、原设备 ID/游标/世代均不改，失败整体回滚。

按用户决定，旧 .header、phub1 Bearer、device add、MCP credential_file 不再可用；不读取或删除旧本地材料，也不自动把旧未知操作换身份发送。旧业务权威/历史/收据和幂等命名空间保留；有旧未知请求须先人工核对实体历史/原收据，不能新登录就重复创建。新版会话到期后重新登录则保留原身份与日志，原样恢复已发送请求。

全量快照使用同步协议 8，冲突接口独立使用版本 1。备份格式 1 严格支持 schema 4–13。旧版本按各自结构和操作验证，只在已验证私有恢复副本升级。schema 13 共用运行时决定校验，核对候选及结果与原收据和历史，并要求已解决候选恰有一次成功决定。恢复产生新世代并撤销全部会话及客户端。新登录与独立上下文完成全部五类型、五种记账 kind 的关联基线后才可写入。旧候选只供核对。

继续一个 Cargo package、正式领域规则和认证事务。权威、派生索引、历史、序号、原收据、候选和决定结果同事务提交/回滚。金额精确 10^-8、记账 Asia/Hong_Kong/实际交易拒绝未来、UTC 纳秒/IANA/DST/全天半开、重复位置、月账期与永久事实均保持。

## 安全依据

密码验证与输入沿用锁定组件。[RustCrypto Argon2 0.5.3](https://docs.rs/argon2/0.5.3/argon2/)、[rpassword 7.5.4](https://docs.rs/rpassword/7.5.4/rpassword/)

会话失效、绑定 CSRF 和密码存储遵循相应安全边界。[OWASP Session Management](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html)、[CSRF Prevention](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html)、[Authentication](https://cheatsheetseries.owasp.org/cheatsheets/Authentication_Cheat_Sheet.html)、[Password Storage](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html)

哈希槽跟随阻塞任务的生命周期，浏览器在 IndexedDB 事务完成后才推进内存中的持久位置。[Tokio spawn_blocking](https://docs.rs/tokio/1.54.1/tokio/task/fn.spawn_blocking.html)、[IndexedDB 事务规范](https://www.w3.org/TR/IndexedDB/#transaction-lifecycle)
