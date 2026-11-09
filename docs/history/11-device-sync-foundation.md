# 阶段 3：最小设备与同步底座

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

日期：2026-10-23（Asia/Hong_Kong，UTC+08:00）。

## 交付与范围

沿用一个 Cargo package、edition 2024、publish=false、Axum/Tokio、bundled SQLite 和 spawn_blocking 存储边界。增加所有者本地设备管理命令，以及经过认证的真实 HTTP 同步接口。无参数仍启动服务器；未增加隐藏测试模式。

sync_records 是仅装载无敏感测试文本的过渡记录，不是待办，也不是五个领域的通用实体框架。_storage_probe 继续只供内部持久化回归使用，没有 HTTP CRUD。正常启动只迁移，不生成设备或示例数据。

本轮授权覆盖阶段 3 和 Git/GitHub 同步。阶段 0–2 的报告、原始证据及本地专用资料保留历史事实。阶段 4、备份恢复、正式待办、客户端、五个业务领域、插件运行时和外部基础设施未实施。

## 设备授权和所有者控制

所有者身份依赖受保护的服务器操作系统账户及数据库文件访问权。首次初始化和每次发放凭据都必须在服务器本机运行正式管理命令；不存在 HTTP 初始化、抢占所有者、登记或发放凭据入口。即使 HTTP 绑定非回环地址，远程未认证请求也不能登记设备。

首次 device add 或正常启动会打开指定数据库并迁移至版本 3。device add 生成独立设备身份和 256 位操作系统安全随机秘密，输出到新建的 0600 文件；程序 stdout/stderr 不输出秘密。文件内容是可由 curl --header @文件 直接读取的 Authorization 请求头。设备 ID 是所有者指定的公开名称，凭据中的名称只有在摘要验证成功后才成为身份。

凭据格式有固定协议前缀、公开设备 ID 和随机秘密。数据库仅存储完整凭据的 SHA-256 摘要；使用 subtle 恒时比较固定长度摘要。请求体中的 device_id 不作为身份，未知字段直接拒绝。摘要、秘密及认证头不进入正常运行日志、错误响应或报告。此方案针对高熵机器凭据，不用于低熵人类密码。

必要依赖：

- getrandom 0.4.3：复用锁文件已有版本，读取操作系统随机源；随机源失败即拒绝登记。
- sha2 0.11.1：RustCrypto SHA-256，未自行实现密码算法。
- subtle 2.6.1：固定长度摘要的恒时相等比较。
- serde_json 1.0.154：复用已有版本，生成持久化请求/响应及协议 JSON。
- Axum 增开 query 功能，使用现成查询参数解析。

Cargo.lock 原有版本保留，只新增 12 个必要依赖项。设计依据：[getrandom 文档](https://docs.rs/getrandom/0.4.3/getrandom/fn.fill.html)、[RustCrypto SHA-2](https://docs.rs/sha2/0.11.1/sha2/)、[subtle](https://docs.rs/subtle/2.6.1/subtle/trait.ConstantTimeEq.html)、[OWASP 会话标识随机性建议](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html)。

管理命令（WSL）：

~~~bash
cd /root/Project
./scripts/dev-env.sh cargo build --locked
install -d -m 700 credentials
./scripts/dev-env.sh target/debug/personal-hub device add terminal-a credentials/terminal-a.header
./scripts/dev-env.sh target/debug/personal-hub device add terminal-b credentials/terminal-b.header
./scripts/dev-env.sh target/debug/personal-hub device revoke terminal-b
~~~

Windows PowerShell 对应调用：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
wsl.exe -d Project --cd /root/Project -- install -d -m 700 credentials
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device add terminal-a credentials/terminal-a.header
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device add terminal-b credentials/terminal-b.header
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device revoke terminal-b
~~~

上面的撤销命令只在需要停用设备时执行。设备 ID、记录 ID 和请求 ID 均为 1–64 字节 ASCII 字母、数字、下划线或连字符。管理入口使用与服务相同的 PERSONAL_HUB_DB_PATH 语义；自定义路径时为每条管理命令和启动命令传入同一路径。PERSONAL_HUB_BIND 的原有解析规则也保留。

| 情况 | 行为 |
|---|---|
| 重复登记已有设备 ID | 退出 1，不修改原摘要；已撤销 ID 同样不能重用 |
| 凭据输出文件已存在或为符号链接 | 退出 1，不覆盖文件，不插入设备 |
| 文件写入/同步或数据库提交失败 | 回滚登记，清理本次独占创建的文件 |
| 管理进程在数据库提交前崩溃 | 可能遗留无效的新凭据文件；核实后改用新文件路径，不覆盖已有文件 |
| 凭据遗失或泄露 | 本机撤销原 ID，以新 ID 登记；无明文找回、续期或自动轮换 |
| 未知、错误、格式无效或已撤销凭据 | 所有数据接口统一 401 unauthorized；不透露设备是否存在 |
| 重复撤销 | 成功；未知 ID 退出 1，不创建设备 |
| 有效期 | 当前没有自动到期；持续有效直到本机撤销 |
| 撤销与在途请求 | 与同步事务按 SQLite 写锁串行；撤销提交后开始的新请求（含缓存重试）均被拒绝；此前已提交的请求不回退 |

所有设备代表同一所有者，具有同等测试记录访问权；本阶段没有角色体系或多租户。所有者须保护数据库、其目录和设备凭据文件。credentials/ 已被忽略，不应复制到文档、聊天、Git、URL 或日志；不要使用 curl -v、set -x 或把令牌写进命令行参数。独立终端只需其凭据副本，不能获得服务器数据库文件。跨主机传输和 TLS 部署留待后续；本地验收均为回环 HTTP。

## HTTP 协议

除 /health 外，下表接口必须携带有效 Authorization Bearer 凭据。HTTP 不允许登记或撤销设备，持有普通设备凭据也不能创建新凭据。

| 方法与路径 | 成功响应 |
|---|---|
| GET /health | 保持 HTTP 200、application/json、精确 15 字节 {"status":"ok"} |
| GET /devices/me | 200，device_id 与 acknowledged_cursor |
| POST /sync/push | 200，提交时的 record 快照与 sequence |
| GET /sync/changes?after=0&limit=100 | 200，changes、next_cursor、has_more、high_watermark |
| POST /sync/ack | 200，acknowledged_cursor |

数据响应与错误带 Cache-Control: no-store；401 带 WWW-Authenticate: Bearer。健康接口不访问数据库，仍仅是进程存活检查。

### 单条提交

每个请求只包含一条变更；不提供部分成功的批量写入。创建和修改使用同一 put 操作：

~~~json
{
  "request_id": "a-001",
  "record_id": "sample-1",
  "base_version": 0,
  "operation": {"type": "put", "content": "non-sensitive test record"}
}
~~~

成功：

~~~json
{
  "record": {"id": "sample-1", "version": 1, "deleted": false, "content": "non-sensitive test record"},
  "sequence": 1
}
~~~

修改必须携带当前版本，例如 base_version=1；成功版本推进为 2。不存在的记录只能用 base_version=0 创建。版本和序号为非负/正的 SQLite i64 整数，不依赖设备时钟。content 是至多 8192 字节 UTF-8 文本，可为空；不是任意业务 JSON。JSON 请求体读取上限 32 KiB，未知字段、重复字段、类型不符、非法 ID/版本均拒绝；操作对象的未知字段也不忽略。

旧版本提交返回 409，保留原记录，只持久化此次冲突的幂等结果：

~~~json
{
  "error": "version_conflict",
  "current": {"id": "sample-1", "version": 2, "deleted": false, "content": "current server content"}
}
~~~

缺失记录的 current 为 null。冲突后应拉取并由调用者决定新内容，用新的 request_id 和正确 base_version 再提交；没有自动合并或以设备时间覆盖。

删除：

~~~json
{
  "request_id": "a-003",
  "record_id": "sample-1",
  "base_version": 2,
  "operation": {"type": "delete"}
}
~~~

成功保留 id、version=3、deleted=true、content=null 的标记，并追加完整删除快照。已删除 ID 永不重新创建：任意新 put/delete 均返回 409 record_deleted 和当前删除标记，包括 base_version=0、过时版本或删除后的最新版本。真正新建记录必须用新 ID。

### 幂等性

幂等键为（认证取得的 device_id，request_id）。同键重试同一类型化内容返回首次保存的 HTTP 状态和 JSON，包括已保存的版本冲突/删除冲突。JSON 空白、属性顺序不影响身份；未知字段不被悄悄丢弃。其他设备可使用相同 request_id。

同键更换 record_id、base_version、operation 或 content 返回 409 idempotency_key_reused，原请求及结果不变。缓存的成功响应是提交当时的快照，可能旧于记录现状，调用者仍应增量拉取；重放不修改记录、不推进版本、不追加变更。

认证和撤销检查在读取缓存之前执行。400、401、409 idempotency_key_reused 及 500 不创建新的缓存项；有效请求产生的业务冲突 409 会缓存。500 表示本事务未提交或未能确认提交；用同一 request_id 和相同内容重试可安全确定结果，不换键盲目重做。

### 增量拉取、分页与确认

after 默认 0，表示尚未见任何变更；limit 默认 100，范围 1–200。服务在同一事务快照中取得当前 high_watermark，并以 sequence>after 严格升序读取 limit+1 条，返回前 limit 条，用额外一条判断 has_more。日志中保留每次变更的完整记录快照和认证取得的来源 device_id，同一记录的多次版本都会出现。

~~~json
{
  "changes": [
    {
      "sequence": 1,
      "record": {"id": "sample-1", "version": 1, "deleted": false, "content": "test"},
      "device_id": "terminal-a"
    }
  ],
  "next_cursor": 1,
  "has_more": false,
  "high_watermark": 1
}
~~~

下一页必须使用 next_cursor，不能用 high_watermark 跳过本页未返回的数据。页间有新写入时，high_watermark 可增大；序号分页继续覆盖这些写入，无 offset 遗漏。has_more 只反映该次读取快照；即使为 false，之后仍可从 next_cursor 继续轮询。

after<0、after 大于当前最大序号、非整数、超出 i64、重复/未知参数返回 400。0 及当前尾部有效；空结果 next_cursor=原 after、has_more=false。合法范围内的序号也可作为位置使用，无须是当前页边界。历史不压缩，因此本阶段没有过期游标或重置快照协议。

拉取本身**不推进设备确认游标**，避免响应丢失后服务误以为终端已应用。终端将变更持久化到自己的本地存储后，再提交：

~~~json
{"cursor": 1}
~~~

POST /sync/ack 接受 0..=当前最大序号。相同游标可重试；低于本设备已确认值返回 409 cursor_regression。服务端持久化 acknowledged_cursor，通过 GET /devices/me 读回；未传 after 的拉取仍从 0 开始，不自动采用确认游标。确认是设备对已应用数据的声明，本阶段不验证其真实本地磁盘，也不限制其必须先拉取对应页；不能将服务端游标替代客户端自己的可靠应用与保存。

### 错误与事务

| HTTP 状态 | 语义 |
|---|---|
| 400 | invalid_json / invalid_query / invalid_mutation / invalid_cursor / invalid_page_limit；不写入 |
| 401 | unauthorized；无凭据、错误、重复认证头或已撤销，身份信息不回显 |
| 409 | version_conflict / record_deleted（缓存业务结果）；idempotency_key_reused / cursor_regression / version_exhausted（拒绝） |
| 500 | internal_error；不暴露 SQL、参数、认证头或内部异常；重试使用原幂等键 |
| 404 / 405 | 未知路由 / 不支持的方法；原有行为保留 |

JSON 解析失败包括超过请求体上限的情况，统一返回 400 invalid_json；认证失败优先返回 401。

每个数据请求在 spawn_blocking 中获取连接锁并执行 BEGIN IMMEDIATE，然后认证、检查撤销并执行操作，最后提交。读请求也短暂持有同样的锁以获得与撤销一致的顺序；这是个人单节点的简化选择。

一次 push 的原子边界为：认证 → 查幂等记录 → 查当前版本 → 修改记录 → 追加变更快照 → 插入幂等结果 → COMMIT。缓存命中仍在认证之后。业务冲突可提交其缓存结果；其他错误退出时事务回滚。设备登记、撤销和确认各自是独立事务。取消 HTTP 连接不会强行中断已经开始的阻塞任务，响应不确定时同键重试。

所有变量 SQL 使用参数绑定；只有固定 SQL/迁移/测试夹具使用 execute_batch。文件操作、安全随机源、SQL、锁等待和关闭均在适当阻塞边界内执行。沿用 5 秒 busy_timeout、foreign_keys 和 synchronous=FULL；不增加数据库服务或改变全局系统设置。

## 迁移与文件职责

仅追加 migrations/0003_device_sync.sql，原版本 1、2 原样保留。版本 3 增加 devices、sync_records、sync_changes、sync_requests。既有 v2 数据库升级后 _storage_probe 行和 revision 原值保留。新版本 schema 检查包含四张表的预期列。

迁移继续在单个 BEGIN IMMEDIATE 中完成所有待执行 SQL 和 user_version 推进；未知版本拒绝、失败回滚、重复启动不重跑的策略不变。新增迁移失败测试在已经创建 devices 和 sync_records 后遇到预置的同名 sync_changes 表，检查真实数据库字节、schema、旧行和版本均未改变。

| 文件 | 职责 |
|---|---|
| src/admin.rs | 本机正式设备管理、独占创建 0600 凭据文件及失败清理 |
| src/auth.rs | 凭据解析/摘要、身份验证及认证事务边界 |
| src/sync.rs | 过渡记录、版本、幂等、删除、分页和确认规则 |
| src/http.rs | 健康检查及认证数据接口、固定错误响应 |
| src/main.rs | 保留无参数服务入口，接入本机命令和数据库共享生命周期 |
| src/storage.rs | 追加版本 3 迁移和 schema 检查，保留原存储边界 |
| tests/device_sync.rs | 两个模拟终端、curl、独立 SQL 断言及真实新进程验收 |
| scripts/check-server.sh | 格式、严格 Clippy、全部测试、构建、阶段 1/2 进程回归 |

## 可重复验收与实测证据

完整入口（Windows / WSL）：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

~~~bash
/root/Project/scripts/check-server.sh
~~~

完整验收已于 2026-10-23 19:49:01（UTC+08:00，脚本 11:49:01Z）从新的 Windows PowerShell 进程、C:\Windows\Temp 工作目录运行，通过绝对路径进入同一 WSL 项目；退出码 0。

| 验证 | 实际结果 |
|---|---|
| cargo fmt --check | 通过 |
| cargo clippy --all-targets --locked -- -D warnings | 全部目标通过，无警告 |
| cargo test --locked | 23 项单元测试 + 8 项真实 HTTP 集成测试，31 passed、0 failed、0 ignored |
| cargo build --locked | 实际编译、链接并启动构建后的服务通过 |
| 本机授权、凭据和撤销 | 初始设备数 0；独立 0600 凭据、摘要存储、合法身份、错误/缺失/重复头、伪造 ID、远程登记不存在、重复登记与撤销均通过 |
| 两个模拟终端 | A 创建 Unicode/引号/换行文本，B 准确拉取；B 修改后 A 拉取到版本 2；来源身份来自认证 |
| 版本竞争 | 同旧版本先提交成功、后提交 409；SQL 确认记录版本 3、原值保留、日志仅 3 条；并发测试也只有一个成功 |
| 幂等 | 顺序/并发重试、JSON 空白及字段顺序变化不增加记录/版本/变更；不同内容 409；按设备隔离；成功与冲突均跨进程重放 |
| 删除与独立记录 | 删除产生版本 4 标记；B 拉取到 content=null；旧版本、base=0 和当前删除版本均不能复活；另一记录准确保留，日志共 5 条 |
| 分页与确认 | 7 条变更分 2 条/页、页间新增、恰好满页、空页、负数/未来/溢出/重复参数均通过；确认不随拉取推进，重复确认有效、回退拒绝 |
| 真实中途 SQL 失败 | 在 sync_requests 插入前的 SQLite 触发器抛出 ABORT；分别在创建/更新/删除已写记录和日志后失败，返回 500；独立连接全量比较记录、版本、日志、幂等、设备和 sqlite_sequence 均与失败前一致 |
| 失败后重试 | 移除仅位于临时数据库的触发器后原键可提交；重放无副作用；再启动新服务器后全量快照保留 |
| 实际进程重启 | 同步验收 PID 10784 → 11129；设备摘要、C 的撤销、版本 3 删除标记、4 条变更、成功/冲突缓存和 A 的确认游标 4 均保留；C 连缓存重试也返回 401 |
| v2 → v3 | 真实服务器保留 17 / old fixture / revision=7；重复启动 schema_version 不变、不重跑迁移 |
| v3 迁移中途失败 | 前两张新表已创建后遇同名表冲突；启动退出 1、不监听；数据库字节、schema、v2 标记和旧行完全保留 |
| 原阶段回归 | 默认/含空格/相对/绝对路径、v1 升级、配置失败、损坏/未知库、迁移失败、健康精确响应、404/405、端口占用、SIGINT 退出 0 均通过 |
| 清理和保护 | 测试服务、临时目录、数据库/侧文件及凭据全部清理；项目默认 data 目录未创建；旧迁移与阶段 1/2 历史报告原样保留 |

不含凭据的实际输出摘录：

~~~text
test result: ok. 23 passed; 0 failed; 0 ignored
PASS cross-process sync: server PID 10784 -> 11129; device verifiers, revocation, version=3 tombstone, 4 changes, cached success/conflict and acknowledged cursor=4 retained
test result: ok. 8 passed; 0 failed; 0 ignored
PASS initialization: schema=3; internal probe is empty; DB ready before HTTP
PASS cross-process persistence: server PID 11994 -> 12092; row=42|cross-process fixture|7; schema=3; migrations not repeated
server-check=passed; test services stopped; temporary databases/side files removed on exit
~~~

完整日志仅在本地 logs/phase3-acceptance.log，被忽略，不随代码上传。首轮输入校验发现 Serde 空枚举变体忽略删除操作的额外字段，已改用受约束的结构变体，针对性复验和上述整体验收均通过。

本轮系统包、工具链、全局 Git、SSH、代理和其他系统配置变更为零；未访问或修改其他项目。阶段 3 必须完成的验收没有未通过项或遗留阻塞。

测试不读取项目默认数据库，所有服务和文件位于自建 TempDir 或固定前缀 /tmp 目录。curl 显式 --noproxy '*'，通过 --header @私有文件读取凭据，令牌不进入 URL、参数或工具输出。故障由测试在独立数据库创建真实 SQLite 触发器实现，主服务无故障注入入口。进程退出守卫和脚本 EXIT trap 只停止自身创建的服务并清理临时目录。

## 已知限制与后续

- 仍是单所有者、单节点串行 SQLite 的最小底座；没有多租户、细分权限、自动过期、在线设备自助登记或凭据找回。
- 没有 TLS 终止、速率限制、公开互联网部署保障或端到端加密；本阶段仅使用回环 HTTP 和无敏感记录。
- 保留全部删除标记、变更历史和幂等请求/响应；会持续占用磁盘。尚无清理、压缩、配额、备份回退后的游标世代或快照重同步协议。
- 单条同步操作且冲突由调用者处理，没有 CRDT、批量事务、自动恢复已删 ID 或任意业务实体平台。
- 进程重启和 SQL 故障已按本阶段要求验证；不等价于断电、损坏文件、硬件故障恢复或长期负载验证。
- 下一阶段按既定路线做基本备份恢复，再做时间领域最小待办；没有提前实施。