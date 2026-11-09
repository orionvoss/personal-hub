# 时间管理最小待办

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

日期：2026-10-24（Asia/Hong_Kong，UTC+08:00）。

## 交付范围与核对

本阶段实现正式待办的创建、单项读取、列表/状态筛选、标题修改、完成/取消完成、删除、两终端同步、正常重启保留、在线备份与恢复。沿用单个 Cargo package、edition 2024、publish=false、Axum/Tokio、Serde/tracing、rusqlite bundled SQLite/Backup API、spawn_blocking 和现有生命周期。

开始时现场 main 与交接 SHA 7b1da14b7f53b89667cd14ff86535251c5143b4a 一致，工作区干净、origin 为既有私有仓库。fetch --prune / pull --ff-only 确认无更新；基线 29 单元 + 15 进程/HTTP 测试通过，随后在新建 feat/time-todos 分支实施。没有重新初始化仓库、回退历史或另建工作副本。

当前 schema **5**、同步协议 **2**、备份格式仍为 **1**。阶段 0–4 报告和原始证据保留当时事实，当前行为以本报告与 README 为准。没有接入真实数据、正式客户端、完整离线终端、日历/日期/提醒、其他领域、插件运行时或部署平台。

## 模型、模块与唯一权威来源

| 位置 | 职责 |
|---|---|
| src/time/mod.rs | Todo 类型、标题和版本规则、领域读写、规范化幂等请求 |
| src/time/http.rs | 正式待办路由、严格请求类型、共用认证/世代/协议边界 |
| todos | 唯一权威的当前待办状态；整个所有者共享 |
| sync_changes | 不可变的历史事件快照，支持增量同步与完整性核对；不是第二份可独立写入的当前模型 |
| todo_requests | 待办专用的持久化成功/冲突收据 |
| src/sync.rs | 全局带类型变更流、游标、确认、恢复基线和协议门禁 |
| src/backup/todos.rs | 待办结构、版本转换、历史及幂等结果的一致性校验 |

最小 Todo：

~~~json
{"id":"todo-1","version":1,"deleted":false,"title":"示例","completed":false}
~~~

id 为调用方选择的稳定 ID，1–64 字节 ASCII 字母、数字、下划线或连字符；request_id 使用相同语法。服务器管理 version，正整数 i64；全局 sequence 也由服务器分配，与设备时钟无关。正常创建的 completed=false。没有增加创建/修改/完成时间、日期或日历元信息。

标题上限为 **1024 个 UTF-8 字节**，不是字符数、UTF-16 单元或视觉字形数。空字符串、按 Rust Unicode whitespace 定义全部为空白、包含 U+0000 的字符串拒绝。保留原始文本、前后空白、换行和 Unicode 编码，不做 trim、正规化或截断。1024 个 ASCII 字节与 256 个 4 字节 emoji 可接受；再多一个字节/emoji 拒绝。SQLite 约束检查字节数和 NUL，HTTP 与备份校验再执行同一套 Unicode 空白规则。

删除保存 id、版本、deleted=true，title/completed 均为 null。当前列表不含删除项，单项读取返回 404；变更流仍包含删除快照。所有新写请求对删除 ID 都是 409 todo_deleted，包括重新创建、最新删除版本或离线旧版本；本阶段没有恢复删除项。历史成功重放可返回当时活快照，但不执行任何写入，终端必须继续同步以取得现状。

_storage_probe 和 sync_records 均保留原有验收用途。旧记录不会转换为待办。record 和 todo 的原始 ID 可以相同；本地同步键必须包含类型。原 /sync/push 只能写 sync_records，不能绕过待办规则访问 todos。

## 正式 HTTP 协议

所有待办接口均需要有效 Bearer 凭据，以及唯一的 X-Personal-Hub-Generation 和 X-Personal-Hub-Sync-Protocol: 2；读取也不能绕过世代。身份只取自认证结果，请求体不接受 device_id。

| 方法与路径 | 请求 | 成功 |
|---|---|---|
| POST /todos | request_id、id、base_version=0、title | 200，{"todo":快照,"sequence":序号} |
| GET /todos/{id} | 路径 ID | 200，{"todo":快照} |
| GET /todos | status=all/incomplete/completed，默认 all | 200，{"todos":[快照]} |
| PUT /todos/{id}/title | request_id、base_version、title | 200，todo 与 sequence |
| PUT /todos/{id}/completion | request_id、base_version、completed: true/false | 200，todo 与 sequence |
| DELETE /todos/{id} | request_id、base_version | 200，删除快照与 sequence |

列表在单个事务快照中返回全部匹配活待办，按 ASCII ID 的 SQLite BINARY 升序，不分页，也没有其他排序或 limit 参数。未知/重复查询参数拒绝。单项未知/已删 ID 为 404 todo_not_found，无效 ID 为 400 invalid_todo_id。所有数据响应/错误使用 Cache-Control: no-store；401 带 WWW-Authenticate: Bearer。GET /health 保留精确协议，GET /devices/me 仍是认证后的身份发现入口，不要求世代/协议头。

创建示例：

~~~json
{"request_id":"a-001","id":"todo-1","base_version":0,"title":"示例"}
~~~

标题修改示例：

~~~json
{"request_id":"b-001","base_version":1,"title":"修改后"}
~~~

完成与取消完成使用同一 PUT 路径，表达明确目标；取消时 completed=false：

~~~json
{"request_id":"a-002","base_version":2,"completed":true}
~~~

严格拒绝未知/重复/缺失字段、错误类型、浮点/负版本、不合法 ID、未配对代理项等无效 JSON。请求体上限 32 KiB；解析/体积错误统一 400 invalid_json，领域值错误为 400 invalid_todo_mutation，查询错误为 400 invalid_query。错误不回显输入、正文、认证头、摘要或 SQL。

### 并发与持久幂等

创建只接受 base_version=0；其他操作必须命中当前版本，未知项或旧版本均 409 version_conflict，包含请求当时的 current 快照或 null。不会使用终端时钟/到达顺序做静默覆盖。同版本竞争只有一个成功；失败者必须同步，再用新 request_id 和正确版本表达选择。

每个接受的新键都产生一次 version+1 和一条变更，即使设置的标题或完成目标已相同。这样不会发生隐式翻转，也没有不带历史的状态写入。相同键重试相同操作只返回首次收据，不再推进版本/sequence；创建默认 false，重复 completed=true 仍保持 true。版本耗尽拒绝，不溢出。

幂等键的完整含义为（认证 device_id，命名空间，request_id）：

- 所有待办写接口共用 todo_requests，规范化请求为 request_id、todo_id、base_version、带类型的 operation。Create、SetTitle、SetCompleted、Delete 的区别属于请求身份；路径 ID 已纳入。
- 规范化使用严格类型的 Serde 序列化；JSON 属性顺序、外层空白、等价字符串转义不影响身份。标题本身的空白和 Unicode 表示保留。
- 同设备同键换 ID、版本、类型或值都是 409 idempotency_key_reused，不会跨接口返回错误类型收据。
- 不同设备可用同键；旧通用记录的 sync_requests 与 todo_requests 隔离，同键不会覆盖或错读。
- 200 和 version_conflict/todo_deleted 的 409 结果持久保存，之后即使现状变化仍重放首次结果。
- 认证、世代、协议、基线拒绝、输入错误、idempotency_key_reused、version_exhausted、内部失败不创建新收据。500/响应丢失时用原键原内容重试，不换键盲写。

事务边界为 BEGIN IMMEDIATE → 认证/撤销 → 世代/协议 → 基线与输入规则 → 幂等 → 当前版本 → todos → sync_changes → todo_requests → COMMIT。领域冲突只提交其收据，其他错误整体回滚；状态、版本、变更、收据和 sqlite_sequence 不会部分提交。认证沿用现有 auth::authorized，全部 SQL/锁等待在 spawn_blocking；没有主服务测试模式或故障开关。

## 同步协议 2 与恢复基线

/devices/me 新增 sync_protocol=2，仍返回 device_id、acknowledged_cursor、sync_generation、baseline_required。所有 /sync/* 和 /todos 请求必须声明协议 2。

| 情况 | 返回，且不访问缓存/写业务 |
|---|---|
| 无效/撤销凭据 | 401 unauthorized，优先于其他校验 |
| 缺世代头 | 400 sync_generation_required |
| 世代格式错误/重复 | 400 invalid_sync_generation |
| 不同世代 | 409 sync_generation_mismatch，优先于协议、版本、游标和幂等 |
| 协议头缺失、非 2、重复 | 409 sync_protocol_upgrade_required |
| 待办写入或旧 push 时尚需恢复基线 | 409 baseline_required |

协议升级是本阶段有意的兼容变化：阶段 4 客户端即使世代正确，也必须升级才可调用同步写、拉取、确认或待办入口。服务器不向旧客户端返回一个遗漏待办的流，旧客户端不能通过旧 /sync/ack 静默跳过未知实体。客户端必须支持本协议的 record/todo 两类；未来遇到未知类型应停止确认并升级，不跳过。

sync_changes 在保留原序号的基础上增加 entity_type、todo_id、title、completed，旧记录事件为 record，正式待办事件为 todo：

~~~json
{
  "sequence": 2,
  "entity_type": "todo",
  "device_id": "terminal-b",
  "todo": {"id":"todo-1","version":2,"deleted":false,"title":"修改后","completed":false}
}
~~~

record 事件保留原 record 快照并新增 entity_type="record"；todo 事件只有 todo 字段，没有伪装成文本的 content。两类共用严格递增的全局 sequence、high_watermark、next_cursor；没有两个互不相通的日志或确认游标。

GET /sync/changes?after=0&limit=100 继续升序读取 sequence>after，limit 默认 100、1–200，使用 limit+1 判定 has_more。终端处理并可靠保存全部类型快照/删除标记，再 POST /sync/ack {"cursor":next_cursor}，不能用 high_watermark 跳页。负数、未来、溢出、重复/未知参数仍拒绝；同游标确认可重试，倒退为 409 cursor_regression。正常拉取不替代确认，历史不压缩。

恢复基线复用原有机制，尾部是包含所有类型的恢复快照 high_watermark：

1. 正式恢复生成新世代、撤销全部旧设备、清零确认；原 ID 不重新启用。
2. 所有者用新 ID 授权 A/B。各端从 /devices/me 固定新世代，明确建立新本地状态，不自动刷新旧队列的世代头。
3. 每端从 0 逐页拉取、应用、确认。基线期间 after 必须为本设备已确认游标，确认不能超出已投递上界。
4. 确认达到恢复时固定尾部后解除写入限制；空历史也要拉空页、确认 0。继续拉完 has_more，处理恢复后新增事件。
5. 以新请求 ID 和已拉取版本继续写入；普通读取不能代替同步基线。世代/基线状态、凭据、成功/冲突缓存和确认均跨正常进程重启保留。

合法数值 after/cursor 或碰巧匹配的 base_version 不能让旧世代获得访问；重放旧缓存也先检查身份和世代。服务端确认仍是终端声明，模拟终端不能证明未来真实客户端磁盘可靠性。

## 迁移与备份兼容

只追加 migrations/0005_time_todos.sql，迁移 1–4 原样保留。迁移 5：

- 创建 todos 和独立 todo_requests。
- 事务内重建 sync_changes，使 record/todo 各有明确字段、约束及外键，保留全部旧 sequence、版本、内容和设备来源。
- 旧设备摘要、撤销、确认、世代、记录、收据和 _storage_probe 不重置、不转义为待办。
- 默认新库无待办；v4 正常启动一次升级，重复启动不重跑；未知版本拒绝。
- 所有待执行迁移与 user_version 同事务推进；即使已创建 todos、复制/替换变更表，后续失败仍整体回滚。

备份格式仍为 1；manifest.schema_version 必须与数据库实际版本一致。create/check 严格支持 **4 和 5**，其他版本拒绝，命令本身不升级来源。schema 4 使用迁移 1–4 在独立内存中构建的精确 schema；schema 5 使用迁移 1–5。完整结构比较、integrity_check、外键、原记录/幂等/序号/进度检查保留，没有放松全部校验。

schema 5 还验证：

- todos 与最后一个事件的版本/标题/完成/删除逐项一致。
- 每个待办从未完成的 v1 开始、版本连续且对应全局序号递增，删除只能是终结版本。
- ID、标题 UTF-8 字节与 Unicode 空白规则，包括历史快照。
- 每个 todo 请求规范化有效，成功响应与操作转换、前一版本、来源设备、事件完全匹配。
- 冲突引用真实保留历史，与该请求应产生的冲突一致。
- 每个全局事件恰好一个正确命名空间的成功收据；待办/旧记录缓存不能互换。
- 序号连续、sqlite_sequence 的名称、计数和尾部一致；不能用重复 sequence 元数据绕过。

旧备份 check 只验证受保护私有副本，不迁移或修改原件。restore 先验证格式 1/schema 4 的完整旧内容，只在已验证的同一私有副本调用正式迁移升至 5，然后建立新世代、撤销旧设备并设置覆盖全部历史的基线；发布前再检查新版完整状态。原备份始终保持字节不变。旧备份没有待办，恢复后待办为空。

schema 5 备份保留待办当前状态、完成值、版本、永久删除标记、全部变更和成功/冲突幂等历史；正常恢复只更换历史身份和设备安全状态。同一备份可恢复到两个不同新目标，得到独立世代。备份后的新建/修改不属于旧快照，不能声称会恢复。

SQLite Backup API、一致读事务、WAL 已提交页、0700/0600、私有校验内容复用、NOREPLACE 原子发布、明确新恢复目标以及失败不打开默认库等原边界不变。恢复升级与安全事务发生在尚未发布的私有副本，任一步失败都不暴露中间结果。格式/文件/路径细节见 [运行指南](../operations.md#本机备份校验和恢复) 与保留历史事实的[阶段 4 报告](12-backup-restore-foundation.md)。

## 构建、操作和可重复验收

从新的 Windows/WSL 进程构建、发放受保护凭据、启动、手动调用及备份恢复的完整命令见 [README](../../README.md)。当前不要求 Windows Rust 或 WSL Codex CLI；沿用 dev-env.sh 和原代理/SSH 路由。

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync todos -- --nocapture
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

~~~bash
cd /root/Project
./scripts/dev-env.sh cargo build --locked
./scripts/dev-env.sh cargo test --locked --test device_sync todos -- --nocapture
./scripts/check-server.sh
~~~

完整验收从 Windows 新执行进程、C:\Windows\Temp 工作目录调用，于 **2026-10-24 08:32:23 UTC+08:00**（日志 00:32:23Z）开始，退出 0。本地 logs/phase5-acceptance.log 被忽略，不上传。实际结果：

| 验证 | 结果 |
|---|---|
| cargo fmt --check | 通过 |
| cargo clippy --all-targets --locked -- -D warnings | 全目标通过，无警告 |
| cargo test --locked | 29 单元 + 25 真实进程/HTTP 集成，共 54 passed，0 failed/ignored |
| 实际构建/启动 | 通过；健康精确内容、配置/监听/路径、SIGINT 和原进程回归保持 |
| 正式业务与两终端 | 全部操作、三种筛选、顺序、独立待办、A/B 编辑/完成/取消/删除传播通过 |
| 输入 | 空/Unicode 纯空白/NUL、1024 字节边界、emoji、原样文本、错误字段/类型/ID/重复字段及畸形 UTF-8 路径均验证 |
| 安全门禁 | 缺失/错误/撤销凭据、伪造 device_id、世代缺失/无效/重复/不同、旧/重复协议及缓存绕过均拒绝 |
| 命名空间 | 相同 record/todo ID 及同键隔离，跨设备独立键，待办跨方法同键不同操作拒绝 |
| 并发/重试 | 并发同键只一次写入，同版本只有一个成功；完成/取消明确目标；顺序重试不翻转或增加事件 |
| 真 SQL 中途失败 | 临时库触发器在 todo_requests 插入前 ABORT；此前 todos/事件已写，独立连接确认状态/版本/日志/缓存/序号整体回滚；移除测试触发器后原键重试成功 |
| 正常新进程 | PID 37368 → 39461；世代、撤销、删除、成功/冲突缓存和 cursor=4 保留，撤销设备不能读旧收据 |
| 在线待办备份 | 58 次实际 HTTP 写与备份命令重叠；快照有 4 条完整待办事件/收据，逐条独立 SQL 核对；WAL-only 完成操作进入快照，普通主文件副本缺少该操作 |
| 时点边界 | 备份之后新建不在旧快照，之后标题修改不改旧快照版本 |
| 当前恢复 | 混合 record/todo 相同原始 ID、已完成待办/删除标记/全部收据保持；重复恢复产生独立身份 |
| 恢复安全 | 旧凭据及缓存 401；新凭据携旧世代的合法游标/匹配版本 409；基线前全部待办写、跳页、盲确认拒绝 |
| 两端恢复后继续同步 | A/B 各从 0 应用并确认包含两类/删除的基线，继续创建、修改、完成、取消、冲突、重试、删除；PID 40239 → 41452 保留新世代/缓存/确认 |
| 阶段 4 旧备份 | 运行时生成格式 1/schema 4 完整历史，原件字节不变；两次恢复到私有副本升级、全旧设备失效；新端基线无待办，之后可建正式待办 |
| v4 正常升级/失败 | 设备、撤销、世代、确认、日志/收据全部保留；迁移 5 替换日志后遇真实同名表冲突，字节/schema/数据/版本整体保留 |
| 新业务损坏拒绝 | 重算正确摘要后，缺表、标题/完成/删除状态、历史、缺失/重复/错误设备收据、错误请求/响应/冲突、序号和未知类型仍拒绝 |
| 原阶段 1–4 | 原 15 集成测试全部保留通过，含旧库升级、SQL 回滚、认证/分页/恢复、真实锁/I/O/中断和发布竞争 |
| 隔离/清理 | 临时 DB/备份/凭据、显式绕过代理、只停止自建服务；临时目录和侧文件清理，项目默认 data 未创建 |

旧备份夹具完全由测试运行时 SQL/受保护文件生成，没有提交数据库二进制、真实备份或明文设备凭据。测试触发器仅在独立临时库中创建，主服务无测试开关。日志与报告只输出计数、版本、PID 和结果，不输出待办正文、认证头、令牌或摘要。

## 环境、Git 与限制

本轮没有系统包、Rust 工具链、Cargo 依赖或锁文件变更，没有修改代理、SSH、镜像、systemd、网络基础配置、AccountingApp 或 cloud-mail。仅复用既有 Windows 桌面 → WSL Project 执行路径；文件补丁工具的 UNC 写入限制通过正常获准的项目文件接口处理，没有建立其他副本。

源码交付按 [Git 工作流](../10-git-workflow.md)：feat/time-todos 验收、逐项审核 staged、提交推送，再快进合并 main、推送并独立核对远端完整 SHA。最终同步 SHA 与工作区状态在交付消息中报告。历史报告、原迁移 1–4、Cargo.toml/Cargo.lock 保留。

本阶段必要验收均已通过。边界包括：单所有者/单节点/串行 SQLite、列表不分页、完整历史/幂等保留且未压缩；无真实离线客户端、CRDT、自动冲突合并、日期提醒、完整时间领域、其他领域、TLS 部署、云/增量/加密备份。正常进程、事务和 I/O 测试不构成断电/硬件故障可靠性证明。
