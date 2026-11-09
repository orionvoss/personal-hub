# 阶段 2：最小持久化底座

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

日期：2026-10-23（Asia/Hong_Kong，UTC+08:00）。

## 交付结果与范围

阶段 2 已完成。沿用阶段 1 的单个二进制 Cargo package、edition 2024、publish=false 和 Axum/Tokio 服务，在正常启动路径中实际打开 SQLite 文件并完成迁移，然后才绑定并宣布 HTTP 监听。服务运行期间保留连接，正常退出时在阻塞任务中显式关闭。

交付仅包含配置、文件持久化、迁移机制和可重复验收。没有实现五个业务领域、设备身份、同步协议、终端客户端、插件运行时或完整备份系统，没有新增存储 HTTP 接口或主服务隐藏测试模式。正常启动不灌入演示数据，未接入个人数据，也未访问 AccountingApp、cloud-mail 等旧项目。

本次先读取 README、AGENTS、全部 docs Markdown、Cargo 清单/锁文件、src、scripts 和忽略规则。AGENTS 中的环境准备范围及阶段 1 报告里的“持久化未实施”属于历史描述；本次范围以用户明确授权的阶段 2 为准，历史报告与证据保持原样。

## 环境复用与存储选择

必要的快速实测确认：目标仍为 Project / Arch Linux / WSL2，当前 root，内核 6.18.33.2-microsoft-standard-WSL2，Rust/Cargo 1.99.1；项目存在且没有 .git。继续通过 Windows 桌面侧 wsl.exe 和现有 dev-env.sh 执行，不重复初始化项目或运行完整环境自检。

| 选择 | 依据与实际版本 |
|---|---|
| SQLite 文件数据库 | 适合当前个人单节点和单服务，支持本地文件、精确整数、事务与事务内 DDL，无需外部数据库服务 |
| rusqlite 0.40.2 | 直接使用连接、参数绑定和事务，避免为当前两个基础迁移引入 ORM、查询宏及通用仓储框架 |
| bundled 功能 | libsqlite3-sys 0.38.2 随项目编译 SQLite 3.53.2；使用已有 C 编译器，无须安装系统 SQLite 开发包 |
| tempfile 3.27.0，仅开发依赖 | 为每项测试分配独立临时目录，退出时自动清理数据库及侧文件 |
| 现有 sqlite3 CLI 3.54.0 | 仅作为实际进程验收辅助工具；应用本身不链接或启动此 CLI |

依据：[rusqlite 文档](https://docs.rs/rusqlite/0.40.2/rusqlite/)、[连接与事务接口](https://docs.rs/rusqlite/0.40.2/rusqlite/struct.Connection.html)、[SQLite 事务规则](https://sqlite.org/lang_transaction.html)。上述具体编译版本由当前 Cargo.lock 和下载后的 bundled 源码核实，实际构建、测试及运行通过。

与原 Cargo.lock 逐项比较，原有 57 个 package/version 条目全部保留，只增加 16 个必要的直接或传递依赖条目，没有升级或删除原有依赖。工具链、系统包与全局配置没有变更。

## 文件与职责

| 文件 | 内容 |
|---|---|
| src/config.rs | 保留监听解析，新增数据库路径解析，测试不修改全局环境或工作目录 |
| src/storage.rs | 文件检查与打开、连接设置、完整性检查、迁移、异步调用边界及关闭 |
| src/storage/tests.rs | 临时文件数据库的 CRUD、重开、迁移、失败与实际回滚检查 |
| migrations/0001_storage_probe.sql | 创建空的 STRICT 内部验收表 _storage_probe |
| migrations/0002_probe_revision.sql | 为旧表增加 revision 列及默认值/正数约束，提供实际升级路径 |
| src/main.rs | 配置 → 注册 SIGINT → 打开/迁移数据库 → 数据库就绪日志 → HTTP 服务 → 关闭数据库 |
| scripts/check-server.sh | 阶段 1、2 的质量检查与真实进程验收，临时目录和进程自动清理 |
| README.md / docs/06-phase-one.md | 当前启动、配置、验收说明及已通过的阶段 2 清单 |
| .gitignore | 补充本地配置、数据库侧文件和备份排除规则；保留 Cargo.lock、迁移和历史证据 |

_storage_probe 只用于持久化底座验收，不代表任何正式业务模型。生产启动只建表，不插入记录；CRUD 的 SQL 只出现在测试代码和针对临时数据库的验收脚本里。

## 配置接口与路径语义

| 项目 | 行为 |
|---|---|
| PERSONAL_HUB_DB_PATH 未设置 | 启动工作目录下的 data/personal-hub.sqlite3 |
| 相对路径 | 在读取配置时，以进程启动工作目录解析为绝对路径 |
| 绝对路径 | 使用指定 WSL/Linux 文件路径，不依赖启动目录 |
| 含空格路径 | 不裁剪、不拆分，按完整文件路径打开 |
| 父目录 | 缺失时递归创建，已有目录复用，不替换同名文件 |
| 已有文件 | 非截断打开；损坏、不兼容或不认识的数据库明确拒绝 |
| 配置错误 | 空值、全空白、非 Unicode、NUL、仅目录语义、:memory: 及 file: URI 均失败 |
| 错误行为 | 指出变量或数据库路径、操作及原因，退出 1，不回退、不删除重建、不启动 HTTP |
| 环境来源 | 只读取进程环境，不加载 .env，不转储环境变量 |

空白文件或没有用户 schema、application_id=0、user_version=0 的空 SQLite 数据库可作为新库初始化；非空的无标识 SQLite 文件不会被擅自接管。新建失败可能保留已创建的父目录和空数据库文件，迁移回滚不负责删除它们，也不会删除已有文件。

默认新库使用 SQLite 的 DELETE 回滚日志模式，连接显式启用 foreign_keys、synchronous=FULL 和 5 秒 busy_timeout。没有切换到内存模式或禁用日志；现有有效 SQLite 文件的 journal_mode 不作强制重配。完整性检查使用 PRAGMA quick_check(1)。

路径被记录在 database ready 和数据库错误上下文中，迁移日志包含起止版本；不记录行数据、完整环境或凭据。

Windows PowerShell 从任意工作目录启动：

```powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo run --locked
```

默认文件明确为 /root/Project/data/personal-hub.sqlite3。使用固定绝对路径和自定义监听：

```powershell
$dbPath = '/root/Project/data/personal hub.sqlite3'
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$dbPath" PERSONAL_HUB_BIND=127.0.0.1:3100 /root/Project/scripts/dev-env.sh cargo run --locked
```

WSL 中：

```bash
cd /root/Project
PERSONAL_HUB_DB_PATH='/root/Project/data/personal hub.sqlite3' PERSONAL_HUB_BIND=127.0.0.1:3100 ./scripts/dev-env.sh cargo run --locked
```

再次启动使用同一路径即可复用。实际验收将上述路径替换为本次 /tmp 临时目录中的含空格路径；没有在项目默认位置写入测试数据。

## 迁移机制与失败原子性

migrations/*.sql 用 include_str! 编译进二进制。代码中的 MIGRATIONS 明确登记版本、名称和 SQL，要求版本从 1 开始连续递增。最后一个已应用版本记录在 PRAGMA user_version；顺序应用机制使它表示已完成的连续版本前缀。当前最新版本为 2。

PRAGMA application_id 使用本地格式标识 0x50485542（PHUB，十进制 1346917698）。它只用于识别文件格式，不是认证、加密或防篡改机制。启动同时检查版本范围、标识和已有预期列；未来版本、负版本、其他应用标识、非空无标识数据库及缺少预期 schema 均失败。

迁移流程：

1. BEGIN IMMEDIATE 获取写锁，再读取版本，避免两个启动进程根据过时版本重复应用。
2. 只接受空白新库或已识别、受支持的旧版本；核对其预期 schema。
3. 在同一个事务中设置应用标识、依次执行全部待应用 SQL、推进 user_version 并检查目标 schema。
4. 全部成功后一次提交；任一步失败显式回滚整个事务，再返回带迁移名和版本的错误。
5. 已是当前版本时不执行迁移 SQL，不更改 schema_version 或数据。

测试分别检查了旧库升级失败和全新初始化失败，关闭后用新的连接读取磁盘：旧库仍为版本 1，旧行未改、revision 未增加、临时表不存在；新库仍为版本 0、application_id=0、schema 为空且文件仍保留。失败测试并未通过删库重建来恢复。

后续添加领域表时，新建下一份 SQL、在 MIGRATIONS 末尾登记并扩展对应 schema 检查和升级/回滚测试；不改写已发布的旧迁移。迁移 SQL 必须能在 SQLite 事务内执行，不包含自行 BEGIN/COMMIT/ROLLBACK、VACUUM 等脱离该事务控制的命令。当前仅有数据库内的事务性 DDL/DML，不执行外部文件或网络副作用；未实现降级迁移或修复损坏文件。

## 异步服务器与生命周期

rusqlite 是阻塞库。文件和目录检查、连接打开、完整性检查、迁移、SQL 调用、连接锁等待和显式关闭均放在 Tokio spawn_blocking 中。单连接由 Mutex 串行保护，SQL 闭包不能携带借用的连接/事务跨越 await；没有在异步运行时线程中直接执行长时间 SQL。current_thread 测试核对 SQL 实际运行线程与异步测试线程不同。

数据库初始化成功才会调用 TcpListener::bind，数据库就绪日志必须早于 HTTP 监听日志。初始化失败返回 1；监听失败也返回 1，并关闭已打开连接。/health 不访问数据库，继续提供进程存活语义。

保持阶段 1 的全部接口：默认 127.0.0.1:3000、PERSONAL_HUB_BIND 格式与端口 0 行为、GET /health 的 200/application/json/精确 15 字节响应、未知路由 404、POST /health 405、启动/监听/错误/关闭日志及 Ctrl+C 退出 0。

## 已执行的验证

自动化完整验收于 2026-10-23 18:18:34（UTC+08:00，程序/脚本日志为 10:18:34Z）开始；随后还完成了新 Windows 前台进程检查。

| 验证 | 实测结果 |
|---|---|
| cargo fmt --check | 通过 |
| cargo clippy --all-targets --locked -- -D warnings | 通过，无警告 |
| cargo test --locked | 22 passed，0 failed，0 ignored |
| cargo build --locked | 实际编译链接通过 |
| 新库初始化 | 自动创建含空格父路径中的文件，application_id 正确，user_version=2，验收表为空 |
| 重复打开/启动 | 行保留，迁移不重跑，schema_version 不变 |
| CRUD 与精确保存 | 参数绑定；Unicode、引号、换行及超过 2^53 的整数 ID 准确；修改/删除不影响另一记录 |
| 事务中途失败 | 三次成功更新/删除/插入后触发真实唯一约束失败；当前连接及关闭重开后均恢复原两行 |
| 旧库升级 | version 1 → 2，旧行保留，新增 revision 默认 1；单元测试和真实服务器启动均通过 |
| 多步迁移失败 | 版本 2 的列变更及版本 3 的建表/写入/修改后故意失败；旧 schema、行和版本全部回滚 |
| 首次迁移失败 | 关闭重开后 schema 为空、标识和版本为 0，原文件保留 |
| 实际跨进程保留 | SQLite 辅助进程写入，服务器关闭并以新 PID 打开同一路径后，由新 SQLite 进程读取到相同行 |
| 路径配置 | 默认相对路径、显式绝对路径、含空格的相对/绝对路径、父目录递归创建均通过 |
| 配置失败进程 | 5 个无效监听值、5 个无效 DB 值均退出 1，不宣布 HTTP 就绪 |
| 代表性打开失败 | 父路径是文件、目标是目录、损坏内容均退出 1；已有文件保留，损坏及阻挡文件 SHA-256 不变 |
| 未知/不兼容库 | 未来、负版本、其他标识、非空无标识、缺失预期 schema 均拒绝；对应测试核对文件字节不变 |
| 真实迁移冲突 | 人工构造的临时 v1 schema 导致 v2 失败；完整 .dump 和实际行/版本保持原样，退出 1 |
| HTTP 回归 | 默认端口、自定义 127.0.0.2:0、200/JSON/精确 body、404/405 通过 |
| 端口占用 | 第二进程退出 1，错误包含地址/OS 原因，原服务继续健康 |
| SIGINT / Ctrl+C | 自动化及 Windows 前台均正常关闭，退出 0，监听释放 |

实际脚本输出摘录：

```text
test result: ok. 22 passed; 0 failed; 0 ignored
PASS initialization: schema=2; internal probe is empty; DB ready before HTTP
PASS cross-process persistence: server PID 2652 -> 2745; row=42|cross-process fixture|7; schema=2; migrations not repeated
PASS real startup migration: version 1 -> 2; old row retained; revision defaults to 1
PASS unknown/future DB: exit=1; files byte-for-byte unchanged; no HTTP readiness
PASS startup migration failure: exit=1; version=1 and complete schema/data retained; no HTTP readiness
server-check=passed; test services stopped; temporary databases/side files removed on exit
```

跨进程验收没有新增服务接口：第一服务器进程实际初始化文件，独立 sqlite3 进程提交固定测试行，第一服务器退出；第二服务器重新打开同一文件，新 sqlite3 进程读取并比较完整字段。Rust API 自身的新增、读取、修改、删除和事务提交/回滚另由临时文件测试直接验证。

新 Windows 进程的额外实测：

- 工作目录为 C:\Windows\Temp，使用 README 的 wsl.exe --cd /root/Project、env 和 cargo run --locked 命令。
- 绝对临时 DB 路径为 /tmp/personal-hub-windows-check.fpFVJnNC/path with spaces/hub.sqlite3。
- 18:20:12 启动默认 3000 端口，18:20:45 实际终端发送 Ctrl+C，正常日志齐全，Windows 调用退出 0。
- 18:20:59 新进程以 3100 端口重开同一文件，没有迁移提交日志；另一新进程读取到版本 2 和 71|fresh Windows process fixture|3，健康检查正确。
- 18:21:24 再次实际 Ctrl+C，退出 0。服务停止后核对临时目录绝对路径并清理，检查无 personal-hub 测试进程，项目默认 data 目录未被创建。

这些时间为 UTC+08:00，程序内日志对应 10:20–10:21 UTC。

可重复执行入口：

```powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
```

脚本将默认配置测试的启动工作目录放在独立 /tmp 目录，其他测试服务显式设置临时 PERSONAL_HUB_DB_PATH，覆盖调用者原有值；不读取用户的已有数据库。EXIT trap 停止自己的 PID 并清理整个自建临时目录，包括数据库日志/侧文件。数据库测试使用 tempfile 独立目录，不写项目默认数据位置。失败检查也只构造和操作本次测试文件。

## 环境与历史保全、剩余事项

本轮没有系统包安装/升级、工具链安装/升级或网络、代理、SSH、镜像、locale、uv、systemd 配置变更。9 份原有配置和交接 ZIP 按阶段 0 基线核对一致；阶段 0 环境报告、阶段 1 报告、开发入口和环境自检脚本继续保留。没有初始化 Git、创建远端仓库、提交或推送。

当前阶段无遗留阻塞。已交付的是本地单服务的持久化底座，尚未验证断电/磁盘硬件故障恢复、长时间高并发运行或一致性备份恢复。设备与同步、五个业务领域及完整备份系统继续按后续阶段推进；不使用真实邮箱、账本、密码或凭据测试。
