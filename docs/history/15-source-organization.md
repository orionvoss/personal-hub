# 源码目录与职责整理

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

日期：2026-10-25（Asia/Hong_Kong，UTC+08:00）。

## 范围与现场基线

本轮仅整理 src、拆分混杂职责、验证、更新当前文档并完成 Git/GitHub 同步，不新增业务功能。现场 main、origin/main 与交接提交 c657cb13a49f3ed60d24505d20db260e14e31e25 一致，工作区干净；fetch --prune / pull --ff-only 无新提交，随后创建 refactor/source-layout。没有回退、自动 stash 或另一工作副本。默认 data 不存在。

沿用单个 Cargo package 和既有工具链，schema 6、同步协议 3、备份格式 1。Cargo.toml/Cargo.lock、迁移 1–6、web/、tests/ 与阶段 0–6 历史报告保留；README、架构和路线图的当前说明更新。旧报告中的源码路径代表当时事实。

## 整理前的问题与依赖

| 旧位置 | 实际职责与混杂问题 |
|---|---|
| main.rs | 日志/退出、命令分流、配置/DB 生命周期、信号和监听集中 |
| config.rs | 配置纯解析和内嵌单元测试 |
| admin.rs | 本机参数/执行、凭据生成/文件安全与登记/撤销事务 |
| auth.rs | 凭据语法/摘要、设备模型、SQL 认证与授权事务 |
| storage.rs | 连接/阻塞工作线程、迁移清单/原子执行、schema 检查/预期结构 |
| http.rs | 全局路由、健康、设备/同步 HTTP、公共响应/错误与路由测试 |
| sync.rs | 世代/协议、旧记录模型/幂等写入、三类快照投影、拉取/确认 |
| backup.rs | 命令、清单、快照、校验副本、路径/权限/发布与恢复 |
| backup/validation.rs | 结构/全局历史检查与旧记录收据校验 |
| backup/{todos,events}.rs | 依赖时间模型/规则的领域历史及收据适配 |
| time/mod.rs | 待办模型、标题/状态规则、SQL 读写集中在模块入口 |
| time/events.rs | 事件模型、规范化/转换、行解码、写入和范围查询 |
| time/{http,events/http}.rs | 正式路由、严格传输请求、认证后门禁与领域调用 |
| time/{dates,page,tests}.rs | 日期/IANA/DST、嵌入资源及混放的日期/事件测试 |

原 HTTP/领域/同步共同依赖 auth::authorized 和 Reply/ApiError，SQL/锁等待依赖既有 Database/spawn_blocking 边界。统一同步流直接构造 Todo/Event；备份适配调用真实 valid/apply/normalize。拆分保留这些依赖的语义，明确适配所在位置。

迁移、页面与备份测试的 include_str! 随文件深度调整；测试 #[path] 关系和 web/ 目录本身无需变化。文件行数只用于发现问题，没有按行数阈值切碎实现。

## 最终目录与逐文件职责

~~~text
src/
├── main.rs  # 仅声明三层并进入 Tokio/app
├── app/
│   ├── cli.rs  # Serve / Device / Backup 分流
│   ├── mod.rs  # 模块声明、短说明与必要导出
│   ├── routes.rs  # 全局路由、32 KiB 限制和健康响应
│   ├── runtime.rs  # 日志、退出、配置/DB 生命周期、监听与 SIGINT
│   └── routes/
│       └── tests.rs  # 原健康/404/405 单元测试
├── core/
│   ├── config.rs  # 进程环境与纯解析器
│   ├── mod.rs  # 模块声明、短说明与必要导出
│   ├── backup/
│   │   ├── commands.rs  # backup 参数及阻塞工作线程入口
│   │   ├── create.rs  # 快照/清单准备、验证和发布
│   │   ├── error.rs  # 不回显底层数据的错误上下文
│   │   ├── files.rs  # 路径/权限、常规文件、摘要和安全发布
│   │   ├── manifest.rs  # 格式常量、清单模型/读取及元数据
│   │   ├── mod.rs  # 模块声明、短说明与必要导出
│   │   ├── restore.rs  # 私有升级、新世代/撤销/基线、新路径发布
│   │   ├── snapshot.rs  # 一致性 SQLite Backup API 与只读连接
│   │   ├── tests.rs  # 原备份/恢复/文件安全单元测试
│   │   ├── verify.rs  # 文件验证、同一私有校验副本与 check
│   │   └── validation/
│   │       ├── database.rs  # schema/完整性/全局历史与收据总检查
│   │       ├── events.rs  # 事件历史/收据适配，复用事件规则
│   │       ├── mod.rs  # 模块声明、短说明与必要导出
│   │       ├── records.rs  # 旧记录收据与保留历史匹配
│   │       └── todos.rs  # 待办历史/收据适配，复用待办规则
│   ├── config/
│   │   └── tests.rs  # 原配置单元测试
│   ├── http/
│   │   ├── error.rs  # 固定错误/状态码和认证响应头
│   │   ├── mod.rs  # 模块声明、短说明与必要导出
│   │   └── reply.rs  # JSON/缓存响应及历史收据还原
│   ├── identity/
│   │   ├── commands.rs  # 本机 device 命令解析/执行
│   │   ├── credentials.rs  # Bearer 解析/摘要，无 Debug/Serialize
│   │   ├── http.rs  # /devices/me
│   │   ├── mod.rs  # 模块声明、短说明与必要导出
│   │   ├── model.rs  # Device 与既有 ID 语法
│   │   ├── provision.rs  # 独占凭据文件及登记/撤销事务的失败原子性
│   │   └── transaction.rs  # SQL 身份验证与授权事务
│   ├── storage/
│   │   ├── connection.rs  # 文件连接、连接锁、spawn_blocking 与关闭
│   │   ├── migrations.rs  # 嵌入原迁移与整体原子执行/升级
│   │   ├── mod.rs  # 模块声明、短说明与必要导出
│   │   ├── schema.rs  # 应用/schema 常量、结构检查和预期结构
│   │   └── tests.rs  # 原持久化/迁移单元测试
│   └── sync/
│       ├── changes.rs  # 统一拉取/分页/投递上界/确认/基线
│       ├── http.rs  # 三个 /sync/* HTTP 入口
│       ├── mod.rs  # 模块声明、短说明与必要导出
│       ├── model.rs  # 原 Push/Operation/Record/Pull/Ack 形状
│       ├── protocol.rs  # 世代语法和世代/协议门禁
│       ├── records.rs  # 仅旧记录的原子版本/幂等写入
│       └── snapshots.rs  # 明确的 record/todo/event 历史行投影
└── modules/
    ├── mod.rs  # 模块声明、短说明与必要导出
    └── time/
        ├── dates.rs  # 严格日期、UTC、IANA/DST 和查询午夜边界
        ├── mod.rs  # 模块声明、短说明与必要导出
        ├── page.rs  # /、/calendar 和两个 /assets/* 入口
        ├── text.rs  # 两类现有时间业务共用的标题政策
        ├── dates/
        │   └── tests.rs  # 原三个日期/时区单元测试
        ├── events/
        │   ├── commands.rs  # 原状态/历史/收据写入，沿用传入事务
        │   ├── http.rs  # 严格传输请求及正式 HTTP 路由适配
        │   ├── mod.rs  # 模块声明、短说明与必要导出
        │   ├── model.rs  # 原快照、规范化请求/操作、查询输入类型
        │   ├── queries.rs  # 行解码、单项/列表或范围查询和确定排序
        │   ├── rules.rs  # 原校验、规范化及版本/永久删除/状态转换
        │   └── tests.rs  # 原事件模型/转换单元测试
        └── todos/
            ├── commands.rs  # 原状态/历史/收据写入，沿用传入事务
            ├── http.rs  # 严格传输请求及正式 HTTP 路由适配
            ├── mod.rs  # 模块声明、短说明与必要导出
            ├── model.rs  # 原快照、规范化请求/操作、查询输入类型
            ├── queries.rs  # 行解码、单项/列表或范围查询和确定排序
            └── rules.rs  # 原校验、规范化及版本/永久删除/状态转换

~~~

所有 mod.rs 仅声明模块、说明边界和必要导出。没有旧根模块兼容别名、重复实现、通用 service/utils 或空领域。HTTP 传输请求留在其适配文件，具有持久语义的领域 Mutation 保留在 model.rs。

较长的生产文件仍为 todos/http.rs（189 行）和 events/http.rs（157 行）：同一组正式接口的传输请求与认证后调用是集中职责。backup/tests.rs（402 行）、storage/tests.rs（394 行）及更大的外部进程测试保留共享夹具和完整场景；外部 tests/ 未参与本轮重排。

## 主要旧新映射

下表中的旧位置以 src/ 为根：

| 旧位置 | 新位置 |
|---|---|
| main.rs | main.rs 与 app/{cli,runtime,routes}.rs |
| config.rs / 内嵌 tests | core/config.rs、core/config/tests.rs |
| admin.rs | core/identity/{commands,provision}.rs |
| auth.rs | core/identity/{model,credentials,transaction}.rs |
| storage.rs、storage/tests.rs | core/storage/{connection,migrations,schema,tests}.rs |
| http.rs 的公共响应/错误 | core/http/{reply,error}.rs |
| http.rs 的路由/健康/测试 | app/routes.rs、app/routes/tests.rs |
| http.rs 的设备/同步入口 | core/identity/http.rs、core/sync/http.rs |
| sync.rs | core/sync/{model,protocol,records,changes,snapshots}.rs |
| backup.rs | core/backup/{commands,manifest,snapshot,files,error,create,verify,restore}.rs |
| backup/validation.rs | core/backup/validation/{database,records}.rs |
| backup/{todos,events}.rs、backup/tests.rs | core/backup/validation/{todos,events}.rs、core/backup/tests.rs |
| time/mod.rs 的待办实现、time/http.rs | modules/time/todos/{model,rules,queries,commands,http}.rs |
| time/events.rs、time/events/http.rs | modules/time/events/{model,rules,queries,commands,http}.rs |
| time/{dates,page}.rs | modules/time/{dates,page}.rs |
| time/tests.rs | modules/time/dates/tests.rs、modules/time/events/tests.rs |
| time/mod.rs 的共用标题政策 | modules/time/text.rs |

## 公共底座与领域协作

app 只组装入口和生命周期。公共身份、存储与 HTTP 核心不读取时间业务模型。时间 HTTP 先进入认证/世代/协议边界，再调用本领域规则与 SQL；rules 不执行 SQL，commands 不开启第二个事务。

core/sync/snapshots.rs 是统一流对三类历史的具体读取适配，直接复用 Todo/Event 快照类型；core/backup/validation/{todos,events}.rs 是备份一致性适配，调用领域规则验证转换与历史。两处具体依赖显式保留，不将规则复制到公共底座，不建立通用实体框架。身份 HTTP 读取同步协议常量补充 /devices/me 元数据。

time/text.rs 承接原待办/事件共用的标题政策，属于时间领域。time 不依赖备份实现或同步快照适配器；同步 records.rs 仍只写旧 sync_records。内部实现默认私有，按实际调用采用 pub(super)、限定祖先或 pub(crate)，没有扩大成外部库 API。

## 保持的行为与兼容

- HTTP 方法、路径、请求/响应、错误/状态码、缓存/认证头、32 KiB 全局限制、页面与资源地址不变。
- 无参数启动、device/backup 参数、环境变量、默认路径、监听、信号和退出码不变。backup 仍在配置/默认数据库打开之前分流。
- 原 record/todo/event 类型及 Serde 属性随声明迁移，字段次序、名称、枚举标签、可选值表达、规范化请求、历史快照和收据形状不变；没有通用序列化重写。
- BEGIN IMMEDIATE 与 spawn_blocking 边界不变：认证/撤销先于世代，世代先于协议、解析、版本、游标和缓存。读请求仍在原认证事务快照内执行。
- 当前状态、版本、统一历史、成功/冲突幂等收据及序号在同一事务内提交或回滚。保留键隔离、并发竞争和永久删除；设备文件/登记的失败清理继续耦合在同一安全流程中。
- todos/events 各自为唯一权威，保留定时/全天、IANA/DST、UTC 纳秒、半开日期、重叠查询、确定排序和原子类型转换。
- schema 6、同步协议 3、备份格式 1 不变；迁移 1–6 字节不变。格式 1/schema 4/5 原件严格只读检查，只有已验证的同一私有恢复副本升级。
- 一致性快照、WAL 已提交页、0700/0600、私有副本复用、拒绝覆盖/安全发布和新路径恢复保持；新世代、旧设备撤销、全类型/删除标记基线保持。
- web/ 原样保留，仅 page.rs 与迁移/测试中相对 include_str! 按深度修改。外部 tests/ 的 #[path] 不变，编译和真实资源请求验证路径有效。

## 本轮实际验证

使用既有 Windows 桌面 → WSL Project 执行路径：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

最终通过运行开始于 **2026-10-25 09:57:57 UTC+08:00**（脚本 01:57:57Z），退出码 0。

| 检查 | 本轮结果 |
|---|---|
| cargo fmt --check | 通过 |
| cargo clippy --all-targets --locked -- -D warnings | 全目标通过，无警告 |
| cargo test --locked | 原 33 单元 + 原 37 真实进程/HTTP 场景，0 failed/ignored/filtered |
| 构建/真实进程 | 构建/链接、空库启动、精确健康/404/405、监听占用、相对含空格路径、SIGINT 退出 0、正常重启和旧迁移回归通过 |
| 历史请求/收据 | 原规范化请求、成功/冲突重放、命名空间和撤销后缓存拒绝运行通过 |
| 三类型与恢复 | record/todo/event 完整分页/确认、删除标记、独立恢复世代与两端完整基线通过 |
| 原子性 | 并发重试/版本竞争，真实 SQL 中途失败后的状态/历史/收据/序号整体回滚通过 |
| 备份 | schema 4/5 原件不变、损坏严格拒绝、私有恢复升级、WAL 状态、真实 I/O/锁失败与发布竞争通过 |
| 嵌入资源 | 新增 /、/calendar、CSS/JavaScript 的 200、Content-Type 与 web/ 校验和核对通过 |
| 辅助源码审计 | 原 38 组 struct/enum 字段/变体声明保留；33 单元测试名和测试体保留；外部测试、依赖、迁移、web/ 和历史报告字节比较一致 |

首轮完整入口在新增资源步骤发现模板没有 cmp，改用脚本已使用的 sha256sum；没有安装工具或改变环境。修正后完整入口重新通过。没有业务修复、删除/忽略测试或放松校验。

### 浏览器针对性冒烟

用原 scripts/calendar-browser-fixture.sh、独立 /tmp、新建模拟设备、0600 凭据文件和正常二进制监听 127.0.0.1:3307。实际浏览器选择临时文件，完成：

- 月视图加载，创建定时事件；月历与当日日议程显示。
- 切换周视图，从议程打开详情，编辑标题并将 09:00–10:00 改为 10:00–11:00；日历/议程显示新结果。
- 独立待办区创建、标记完成、修改标题；刷新后事件与待办结果保留。
- 退出连接显示内存凭据、当前数据与未确认请求已清除，关闭本次标签。

无凭据内容的截图只存本地可视化目录，不提交 Git。此为按路径移动风险选取的冒烟范围，没有重跑历史报告中的全部 DST、窄窗口、冲突/故障重试、撤销和恢复页面操作；相关自动化场景本轮完整运行，历史浏览器证据保留在 docs/14。

### 隔离与清理

全部测试使用独立 TempDir、临时库/备份/侧文件、模拟凭据和进程；curl 显式 --noproxy '*'，不打印业务响应正文、令牌、认证头或摘要。没有读取或迁移用户实际库，没有初始化真实所有者。

完整脚本清理自建服务与目录。浏览器服务在核对可执行文件与唯一临时 DB 路径后收到 SIGINT、正常退出，夹具退出钩子删除其目录和凭据；默认 data 未创建。没有删除用户文件、原环境证据或历史资料；没有工具链、全局 Git/SSH/代理/镜像/systemd/网络或其他项目变更。

## 后续阅读与修改入口

1. 先读 README、本报告和 docs/02，再按需读相应历史业务报告了解协议。
2. 服务启动/退出看 app/runtime.rs；路由组合看 app/routes.rs；参数分流看 app/cli.rs。
3. 身份/事务顺序看 core/identity/transaction.rs 和 core/sync/protocol.rs；不要在领域内开启第二个事务。
4. 待办/事件先看对应 model.rs、rules.rs，再看 queries.rs/commands.rs 与 HTTP；历史类型具有持久序列化语义。
5. 涉及领域历史时同步审视 core/sync/snapshots.rs 与 core/backup/validation 适配；改变持久形状需要未来单独任务，不能借搬迁改协议。
6. 持久化从 storage/migrations.rs、schema.rs 与原始 migrations/ 开始；备份从 create/verify/restore 流程读到 snapshot/files 安全边界。
7. 验证走 scripts/check-server.sh，浏览器使用原隔离夹具。tests/ 的原 37 场景继续作为跨进程/HTTP 与历史兼容基线。

## Git 交付与限制

按 docs/10-git-workflow.md 逐项审计 staged、敏感/二进制/制品路径，提交推送任务分支，再快进 main、推送并独立核对远端完整 SHA。最终提交与远端结果在交付消息报告，避免文档自引用 SHA。只提交源码、必要验收脚本与正式文档。

必要整理和验证均已完成，没有必须扩展修复的业务缺陷，没有未通过或阻塞的必要项目。原产品边界保持：单所有者/单节点、串行 SQLite、完整历史和收据、在线本机页面；没有新增领域、离线客户端、历史压缩、自动合并或插件平台。正常进程与 SQL/I/O 测试不构成断电/硬件故障证明。
