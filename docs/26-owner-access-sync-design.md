# 单所有者认证与同步冲突合同

当前增量：schema 18、同步协议 12；多执行时段与完成时间见[执行时段合同](time-execution.md)，重复待办与网页提醒见[重复待办合同](time-recurring-todos.md)。五模块网页产品正在按[固定进度清单](30-web-product-progress.md)继续实施。下文旧阶段数字与完成边界以该当前合同为准。

网页与本机 MCP 使用同一把所有者访问密钥换取会话。同一对象的所有并发修改保留候选，由所有者手动确认。访问密钥与浏览器实测见[本机试用报告](history/29-access-key-preview.md)。

## 范围与决策

系统始终只有一个所有者。所有网页、设备和 AI 操作同一份逻辑数据，不注册、不引入角色或用户隔离。访问认证保护外部访问；同步身份保存每端进度和幂等空间，两者独立。

| 事项 | 已确认要求与本轮实现 | 建议或尚待决定 |
|---|---|---|
| 部署 | Windows 浏览器与本机 MCP 使用回环试用入口 | 正式域名与部署另定 |
| 初始化、登录 | 实例主机在明确数据库上生成访问密钥，网页粘贴后保持 Cookie 会话 | 初始化入口为本机 CLI |
| MCP | mcp login 用同一访问密钥，自动保存程序会话，后续以本机 stdio 启动 | 每个适配器有独立私有状态目录 |
| 旧接入 | 旧账号密码、.header、phub1、device add 和 credential_file 均停用 | 旧账号库由实例主机执行转换 |
| 独立新增 | A、B 后甲新增 C、乙新增 D，保留 A、B、C、D | 实体和操作 ID 发送前稳定，不全库覆盖 |
| 不同对象修改 | 均经正式领域 API，保留两项；引用/余额等约束仍执行 | 约束冲突明确失败，不静默丢增量 |
| 同对象不同字段 | 保留共同旧值、本地候选、冲突时远端及最新远端，手动决定 | 不自动组合“安全字段” |
| 同字段/文本增补 | 双方追加也人工决定；不按长度、时间或设备选择，不拼字符串 | 没有自动文本合并或默认顺序 |
| 删除/修改 | 显式 tombstone 永久保留，列表缺项不等于删除，候选单独保存 | 保留已删内容须明确新建新 ID |
| 处理期间再变化 | 决定固定查看时 expected_version，应用前再校验 | 再冲突须重看并新建决定，不换最新版强写 |
| 基准/历史/状态缺失 | 停止猜测，候选仍可核对 | 恢复原状态/完整基线，或导出后明确另建内容 |

交付对象是服务端、现有在线网页、本地 MCP、两个持久化隔离模拟端。日程／记账已接入独立离线草稿、只读副本与重连核对，密码库使用专用密文草稿；不提供原生客户端或通用自动发送队列。项目／时期与子任务现已接入同一同步及冲突机制，规则见[日程关系合同](time-projects.md)；日程整体尚未完成。

## 认证与同步身份

`owner init`、`owner convert` 和 `owner rotate` 要求显式 `PERSONAL_HUB_DB_PATH` 与本机输出终端。密钥由系统 CSPRNG 生成 32 字节随机数，带 `phubk1_` 前缀和 64 个小写十六进制字符。服务端只保存 SHA-256 验证值并以固定长度比较。原始密钥仅在本机初始化、转换或轮换时显示一次，登录通过 POST 正文传输。

POST /auth/login 接收 `access_key`，检查 Origin 和唯一的 `X-Personal-Hub-Login: 1` 标记后签发随机会话。网页 Cookie 为 HttpOnly、SameSite=Strict、Path=/，绝对 30 天、闲置 7 天。HTTPS 使用独立的 `__Host-phub_session` Secure Cookie。GET /auth/session 返回会话绑定的 CSRF。网页业务请求验证会话、CSRF 和 Fetch Metadata，拒绝重复或混合 Cookie/Bearer，接口不开放 CORS。每库固定一分钟窗口最多 30 次登录尝试，每进程最多两个登录工作槽。密钥校验与签发使用同一写事务。

后端只允许回环监听。回环 HTTP 校验网页的同源 Origin，本机程序请求可省略 Origin。配置 PERSONAL_HUB_PUBLIC_ORIGIN 后，登录必须匹配 HTTPS 入口的 Host 和 Origin，反向代理保留这两个请求头。部署模板见[运行指南](operations.md)。

退出立即撤销当前会话。`owner rotate` 在同一事务更换验证值、推进密钥 epoch 并撤销全部会话。`owner revoke-all` 只撤销会话。缓存与重试先重新认证。重新登录恢复原同步身份、游标、幂等空间和未知请求。`device revoke <client-id>` 永久撤销指定上下文及直接会话，保留原历史供核对。

网页 Cookie 跨页面保持；后台 /auth/client 为日程、记账分别管理 ID 与随机恢复证明，各有独立 cursor 和未确认槽。恢复证明本身不能读取业务，必须先验证所有者会话。Web Locks 防止两个标签争用同一页面上下文。

MCP 的 `mcp login` 使用隐藏输入换取独立程序会话，绝对 90 天、闲置 30 天。`state_dir/login.json` 只保存程序会话与恢复证明，普通重登保留原 ID 和日志。每个 MCP 实例使用独立 state_dir。详见[MCP 合同](mcp.md)。

## 状态归属和持久顺序

| 状态 | 服务端 | 当前客户端 |
|---|---|---|
| 业务权威、版本、删除、规则 | 原领域表及正式事务 | 只读快照，不可任意回写为第二份权威 |
| 最后共同版本 B | 从完整 sync_changes 精确按实体/版本重建；0 表示不存在 | 模拟端每个本地操作分别保存基准；MCP 取精确历史版本，网页保留编辑版本 |
| 本地未上传 L | 确定冲突后保存候选 | 模拟端持久脏项；MCP 保留未发送 drafts；网页将未提交草稿和已提交未知请求分开保存；密码库只有完成加密的草稿可以持久保留 |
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

网页逐项手动选择支持待办、单次事件、账户、普通交易；每个不同部分无默认项。时间/时区、完整计划、任务关系组、账户币种配置、交易类型/日期/双端/金额成组选择，再经领域验证。文本只能整体选择，需新文字时经正式编辑明确修改。项目、复杂系列/计划/调整/账期显示共同基准及明确操作，支持完整候选或保留远端，不构造通用字段拼接。MCP 四个冲突工具仅允许整体候选、保留远端和明确另建；部分内容可用现有正式工具另作明确操作，旧冲突仍须明确关闭。

“本地候选”由保存的正式操作表达；待办的局部原操作会展开为该候选的完整详情，系列/计划/调整/账期仍执行原操作的保留与关联规则。自动另建不能省掉已完成待办的完成状态、系列例外、账户身份或复杂操作；这些情况明确拒绝快捷另建，保留全部候选，须按正常业务入口逐项新建/核对后再决定关闭。永久删除合同不会因此放宽。

bill_period 永久处理事实不得改写或重开；确认/跳过竞争保留首次事实与候选，不能产生第二笔交易。最后应用若版本不符，持久返回 conflict_remote_changed；原决定保持失败结果，必须重看并新建决定。共同基准不可用时禁止 submit/recreate；候选可查看、导出核对或明确保留远端。网络/500/取消/丢响应是未知，不等于确定失败。

## 迁移和兼容边界

迁移 14 保留迁移 1–13。打开旧库时，原子移除旧账号及密码验证表、撤销旧会话，并为已有所有者保留待转换标记。实例主机通过 `owner convert` 生成新验证值。正常转换和轮换保留原客户端、游标、世代、候选、决定、业务历史和原请求／收据字节。

按用户决定，旧 .header、phub1 Bearer、device add、MCP credential_file 不再可用；不读取或删除旧本地材料，也不自动把旧未知操作换身份发送。旧业务权威/历史/收据和幂等命名空间保留；有旧未知请求须先人工核对实体历史/原收据，不能新登录就重复创建。新版会话到期后重新登录则保留原身份与日志，原样恢复已发送请求。

全量快照使用同步协议 12，冲突接口独立使用版本 1。备份格式 1 严格支持 schema 4–18。旧原件按相应版本结构与操作严格校验，升级作用于经验证的恢复副本。schema 13 起核对候选、决定与原收据和历史。schema 14 再核对会话 epoch 与有效密钥。schema 15 追加项目和任务关系，保留旧请求／收据原文；新增请求按 reference_sequence 重建当时引用状态，并核对图约束与原结果。恢复产生新世代并撤销全部会话及客户端。新登录与独立上下文完成全部八类型、五种记账 kind 的关联基线后才可写入。旧候选只供核对。

继续一个 Cargo package、正式领域规则和认证事务。权威、派生索引、历史、序号、原收据、候选和决定结果同事务提交/回滚。金额精确 10^-8、记账 Asia/Hong_Kong/实际交易拒绝未来、UTC 纳秒/IANA/DST/全天半开、重复位置、月账期与永久事实均保持。

## 安全依据

密钥生成使用系统随机数，终端输入沿用隐藏输入组件。[getrandom](https://docs.rs/getrandom/0.4/getrandom/)、[rpassword 7.5.4](https://docs.rs/rpassword/7.5.4/rpassword/)

会话失效及绑定 CSRF 依据相应安全边界。[OWASP Session Management](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html)、[CSRF Prevention](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html)

登录工作槽跟随阻塞任务的生命周期，浏览器在 IndexedDB 事务完成后才推进内存中的持久位置。[Tokio spawn_blocking](https://docs.rs/tokio/1.54.1/tokio/task/fn.spawn_blocking.html)、[IndexedDB 事务规范](https://www.w3.org/TR/IndexedDB/#transaction-lifecycle)

## 密码库同步与手动决定

协议12追加 `vault` 密文快照；header 与 item 各自独立版本，不整库覆盖。普通冲突详情仅返回身份／版本及 `browser_required=true`，普通决定和应用拒绝密码库。专用 `/vault/conflicts/{id}` 返回加密候选，由网页本机认证解密；item 另建必须新ID重新加密，header 只能保留当前或用当前可解锁头重新包装。有限检查拒绝复用已知候选密文，不宣称服务端可检验 AEAD。主密码变更不是 DEK 轮换。MCP仅提供非秘密状态，验证同步快照后仅持久化所需元数据，详情见[密码库安全模型](vault-security.md)。
