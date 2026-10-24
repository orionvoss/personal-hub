# Personal Hub

个人自托管管理系统，采用 Rust 模块化单体。最终产品包含时间、财务、资料、邮件、密码库五个内置领域，并计划支持各端完整离线使用及联网同步；需求见[产品范围](docs/01-product-scope.md)。

**时间管理最小待办已完成（2026-10-24）**：经过认证的真实 HTTP 增删改查、完成/取消完成、两终端同步、冲突与幂等、进程重启、在线备份及恢复。当前为 **schema 5、同步协议 2、备份格式 1**；格式 1/schema 4 的阶段 4 旧备份仍可安全检查和恢复升级。实现与验收见[本阶段报告](docs/13-time-todo-foundation.md)。

单个 Cargo package，edition 2024，publish=false；Axum/Tokio、Serde/tracing、rusqlite bundled SQLite/Backup API，阻塞操作使用 spawn_blocking。正式业务目前只有最小待办，没有客户端、日历、日期/提醒、其他四个领域或完整插件运行时。正常启动没有设备或示例记录；sync_records 继续是独立的无敏感测试载体。

## 构建、授权与启动

Windows PowerShell，从任意目录执行：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
wsl.exe -d Project --cd /root/Project -- install -d -m 700 credentials
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device add terminal-a credentials/terminal-a.header
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device add terminal-b credentials/terminal-b.header
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub
~~~

WSL 对应命令：

~~~bash
cd /root/Project
./scripts/dev-env.sh cargo build --locked
install -d -m 700 credentials
./scripts/dev-env.sh target/debug/personal-hub device add terminal-a credentials/terminal-a.header
./scripts/dev-env.sh target/debug/personal-hub device add terminal-b credentials/terminal-b.header
./scripts/dev-env.sh target/debug/personal-hub
~~~

上述命令用于所有者决定建立的实例；本轮验收只用了独立临时数据库，没有执行默认库初始化。已有设备 ID（含已撤销）或凭据输出路径不可重用。设备凭据独占写入 0600 新文件，数据库仅存摘要；不打印、cat、提交或放入 URL/命令行，不使用 curl -v 或 set -x。HTTP 没有设备登记、所有者初始化或凭据发放入口。全部设备代表同一所有者。

撤销设备：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device revoke terminal-b
~~~

撤销提交后，新请求和缓存重试均为 401。遗失凭据时撤销旧 ID，再登记新 ID。自定义数据库时，管理命令和服务必须传入同一 PERSONAL_HUB_DB_PATH。

| 配置/行为 | 当前语义 |
|---|---|
| PERSONAL_HUB_BIND 未设置 | 127.0.0.1:3000 |
| 显式监听 | 数字 IP:端口，IPv6 用 [::1]:3000；端口 0 由 OS 分配 |
| PERSONAL_HUB_DB_PATH 未设置 | 启动工作目录下 data/personal-hub.sqlite3 |
| 相对路径、空格 | 按启动目录解析，保留完整路径 |
| 正常启动 | 验证配置 → 打开/迁移数据库 → 启动 HTTP；重复启动不重跑迁移或更换世代 |
| 无效配置/打开/监听失败 | 退出 1，不回退；Ctrl+C 正常关闭退出 0 |
| 配置来源 | 进程环境，不加载 .env |
| 日志 | 生命周期、路径、版本；不记录待办正文、凭据、认证头或摘要 |

例如自定义运行实例：

~~~powershell
$dbPath = '/root/Project/data/selected.sqlite3'
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$dbPath" PERSONAL_HUB_BIND=127.0.0.1:3100 /root/Project/scripts/dev-env.sh target/debug/personal-hub
~~~

另一新 Windows 进程可验证健康：

~~~powershell
wsl.exe -d Project -- curl --noproxy '*' -fsS -i http://127.0.0.1:3000/health
~~~

GET /health 精确为 HTTP 200、application/json、15 字节 {"status":"ok"}，仅表示进程存活。

## 待办 HTTP 操作

先用本设备的凭据 GET /devices/me，固定返回的 sync_generation；响应也包含 sync_protocol=2、acknowledged_cursor、baseline_required。除 /health、/devices/me 外，所有 /todos 与 /sync/* 请求均需认证及以下两个唯一请求头：

~~~text
X-Personal-Hub-Generation: <本终端已固定的 sync_generation>
X-Personal-Hub-Sync-Protocol: 2
~~~

认证/撤销检查先于世代，世代先于协议、版本、游标和幂等缓存。缺世代头为 400 sync_generation_required；无效/重复为 400 invalid_sync_generation；世代不符为 409 sync_generation_mismatch。协议缺失、非 2 或重复为 409 sync_protocol_upgrade_required。旧客户端必须升级才能读变更、确认或写入，不能忽略待办后假装应用了完整历史。

| 方法、路径 | 严格 JSON 请求体/查询 |
|---|---|
| POST /todos | {"request_id":"a-1","id":"todo-1","base_version":0,"title":"示例"} |
| GET /todos/{id} | 无请求体；不存在或已删除为 404 todo_not_found |
| GET /todos | status=all（默认）、incomplete、completed；按 ID 的 ASCII/BINARY 升序，不分页 |
| PUT /todos/{id}/title | {"request_id":"b-1","base_version":1,"title":"修改后"} |
| PUT /todos/{id}/completion | {"request_id":"a-2","base_version":2,"completed":true}；false 取消完成 |
| DELETE /todos/{id} | {"request_id":"b-2","base_version":3} |

成功写入统一返回 200，包含 todo 快照和全局 sequence。单项读取返回 {"todo":...}，列表为 {"todos":[...]}。活待办示例：

~~~json
{"id":"todo-1","version":1,"deleted":false,"title":"示例","completed":false}
~~~

ID 和 request_id 为 1–64 字节 ASCII 字母、数字、下划线或连字符。标题最多 **1024 个 UTF-8 字节**，拒绝空字符串、Unicode 纯空白和 NUL；不裁剪、不做 Unicode 规范化、不截断。正常创建未完成。字段、重复字段、类型和查询参数严格校验，JSON 请求体上限 32 KiB。

每个新写请求都必须提供服务器当前 base_version；创建只能为 0。相同版本竞争只有一个成功，另一个 409 version_conflict，返回 current；缺失项 current=null。新 request_id 重复设置相同标题/完成目标仍推进一个版本并产生一条变更；同键同内容重试返回首次状态及快照，不再次推进。完成接口设置明确 true/false，重试不会翻转。

待办幂等键为（认证设备，todo 命名空间，request_id），所有待办写接口共用；规范化内容包含 ID、base_version 和操作类型/值。跨接口同键不同含义为 409 idempotency_key_reused；不同设备可独立用同键，旧通用记录有独立命名空间。成功和版本/删除冲突持久缓存；500 后使用原键原内容安全重试。缓存快照可能旧于现状，应继续同步。

删除推进版本，保留 deleted=true、title=null、completed=null 的永久标记。普通列表不显示、单项读取为 404；同步传播该标记。新请求对已删除 ID 一律 409 todo_deleted，不能用旧请求或 base_version=0 复活。历史成功重放只返回当时收据，不改变当前删除状态。

## 两个终端操作与可重复演示

新 Windows 进程可直接执行完整两终端演示，自动授权 A/B、运行真实服务、发送 curl、独立读库并清理：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync todos -- --nocapture
~~~

其中 two_terminals_use_formal_todos_filters_explicit_targets_and_typed_shared_history 验证 A 新建、B 拉取和编辑/完成、A 拉取及取消完成、B 拉取及删除，含筛选、独立记录与类型隔离。todo_backup_restore_reauthorizes_two_terminals_and_keeps_new_history_across_process_restart 验证恢复后的两终端完整基线和继续同步。

手动操作可从另一 Windows 窗口进入 WSL：

~~~powershell
wsl.exe -d Project --cd /root/Project
~~~

终端 A（先从 /devices/me 取得公开世代，固定输入，不自动采纳不同历史）：

~~~bash
curl --noproxy '*' -fsS --header @credentials/terminal-a.header \
  http://127.0.0.1:3000/devices/me
read -r generation
a() {
  curl --noproxy '*' --fail-with-body --silent --show-error \
    --header @credentials/terminal-a.header \
    --header "X-Personal-Hub-Generation: $generation" \
    --header 'X-Personal-Hub-Sync-Protocol: 2' "$@"
}
a --json '{"request_id":"a-create","id":"example-todo","base_version":0,"title":"example"}' http://127.0.0.1:3000/todos
a 'http://127.0.0.1:3000/todos?status=incomplete'
~~~

终端 B 单独读取 /devices/me 并固定世代，再拉取、修改：

~~~bash
curl --noproxy '*' -fsS --header @credentials/terminal-b.header \
  http://127.0.0.1:3000/devices/me
read -r generation
b() {
  curl --noproxy '*' --fail-with-body --silent --show-error \
    --header @credentials/terminal-b.header \
    --header "X-Personal-Hub-Generation: $generation" \
    --header 'X-Personal-Hub-Sync-Protocol: 2' "$@"
}
b 'http://127.0.0.1:3000/sync/changes?after=0&limit=100'
b --request PUT --json '{"request_id":"b-title","base_version":1,"title":"edited"}' http://127.0.0.1:3000/todos/example-todo/title
~~~

上述版本仅适用于该 ID 第一次创建后的连续示例；实际使用响应中的版本。A 继续用 base_version=2、completed=true 调用 completion，B 用版本 3 和 false 取消完成，A 用版本 4 删除；方法与请求体见上表。每次另一终端增量拉取即可看到变化。

变更为带 entity_type 的 record 或 todo，每条只包含对应类型快照。终端必须处理全部类型并保存删除标记；本地键应为（类型，ID）。从 after=0 起以全局 sequence 升序分页；limit 默认 100，范围 1–200。应用并可靠保存一页后 POST /sync/ack {"cursor":next_cursor}，再用 next_cursor 拉下一页，不能用 high_watermark 跳页。具体请求与基线限制见[协议说明](docs/13-time-todo-foundation.md#同步协议-2-与恢复基线)。这些示例与模拟终端不构成正式离线客户端。

## 本机备份、校验和恢复

~~~text
personal-hub backup create <existing-db> <new-backup-directory>
personal-hub backup check <backup-directory>
personal-hub backup restore <backup-directory> <new-restore-directory>
~~~

显式使用已有来源及新目标，父目录须存在；支持空格，拒绝已有文件/目录/符号链接、路径别名和覆盖。目标末尾不带 /，不用 . 或 ..。恢复发布 <new-restore-directory>/database.sqlite3，不原地恢复，不自动切换或停止服务。

| 格式 1 来源 | create / check | restore |
|---|---|---|
| schema 4 | 严格按旧 schema/同步历史检查，不迁移来源或备份 | 在已验证的私有副本升级到 5，再建立新世代 |
| schema 5 | 检查待办、历史、版本、删除、幂等及原有结构 | 保留完整快照，建立新世代 |
| 其他/未知版本 | 拒绝 | 拒绝 |

SQLite Backup API 固定完整已提交快照，包含未检查点 WAL。快照时点是首笔成功读取，不能声称包括其后新建或修改。目录 0700，database.sqlite3/manifest.json 0600，私有准备并以拒绝覆盖的原子重命名发布。清单摘要用于损坏检测，没有加密/签名；不含明文凭据、SSH、代理或环境资料。

check 不迁移或修改原件；restore 实际使用已校验的那份私有内容。全部备份子命令绕过服务配置，不打开默认库。失败清理本次暂存；强制终止可留下 0700 .personal-hub-pending-*，不作为正式备份接受。重命名后退出前中断或父目录同步失败，完整目标可能已存在，应先检查明确目标，使用新目标重试。

Windows 操作示例（由所有者选择实际已存在来源）：

~~~powershell
$sourceDb = '/root/Project/data/personal-hub.sqlite3'
$backupDir = '/root/Project/backups/manual-001'
$restoreDir = '/root/Project/restores/recovery-001'
wsl.exe -d Project --cd /root/Project -- install -d -m 700 backups restores credentials
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub backup create "$sourceDb" "$backupDir"
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub backup check "$backupDir"
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub backup restore "$backupDir" "$restoreDir"
$restoredDb = "$restoreDir/database.sqlite3"
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$restoredDb" /root/Project/scripts/dev-env.sh target/debug/personal-hub device add restored-a credentials/restored-a.header
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$restoredDb" /root/Project/scripts/dev-env.sh target/debug/personal-hub device add restored-b credentials/restored-b.header
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$restoredDb" PERSONAL_HUB_BIND=127.0.0.1:3100 /root/Project/scripts/dev-env.sh target/debug/personal-hub
~~~

WSL 使用相同 positional 参数和 ./scripts/dev-env.sh；需要自定义库时前置 PERSONAL_HUB_DB_PATH=...。旧备份恢复后待办为空，不自动解释 sync_records 或灌入示例。当前备份保留待办状态/历史；同一备份恢复两次得到独立世代。

恢复一律撤销原设备、清零确认，旧凭据无法读取缓存。用新 ID 授权 A/B，各自从 /devices/me 固定新世代，使用协议 2 从 0 拉取并确认含所有类型及删除标记的基线；即使空历史也要拉空页、确认 0。基线期间不能跳页、盲确认或写入，确认到恢复基线尾部才解除写入限制。不能只给旧队列替换当前世代头后重发。

## 完整验收与交付边界

Windows：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

WSL：

~~~bash
/root/Project/scripts/check-server.sh
~~~

入口执行 cargo fmt --check、cargo clippy --all-targets --locked -- -D warnings、cargo test --locked、实际构建及进程回归。本阶段实际通过 **29 项单元测试 + 25 项真实进程/HTTP 集成测试**，原 15 项集成测试均保留。

所有验收使用独立临时库、备份和模拟凭据，curl 显式 --noproxy '*'，实际停止并以新 PID 重启；不读取用户实际数据库，不初始化真实所有者，不输出正文或秘密。测试服务、临时库/侧文件/凭据/备份均清理；项目默认 data 未创建。本地验收日志留在被忽略的 logs/。正常进程测试不等于断电或硬件故障证明。

仓库为私有 [orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)，origin=git@github.com:orionvoss/personal-hub.git；只在 WSL /root/Project 使用 Git，任务分支验收后合并同步 main，见[Git 工作流](docs/10-git-workflow.md)。只上传源码、迁移、Cargo.lock、必要脚本和正式文档；数据库、备份/清单、凭据、日志、构建、原 ZIP、阶段 0 报告和机器专用资料留本地。不能只依赖 .gitignore。

本轮无系统包、工具链、Cargo 依赖或锁文件变化；没有改动代理、SSH、镜像、systemd、网络基础配置、AccountingApp 或 cloud-mail，也不要求安装 WSL Codex CLI。

| 文档 | 用途 |
|---|---|
| [AGENTS](AGENTS.md) / [产品范围](docs/01-product-scope.md) / [架构](docs/02-architecture.md) | 协作、范围和模块边界 |
| [路线图](docs/06-phase-one.md) / [安全边界](docs/07-safety-and-report.md) | 已完成条目及数据保护 |
| [阶段 1](docs/08-server-foundation.md) / [阶段 2](docs/09-persistence-foundation.md) / [阶段 3](docs/11-device-sync-foundation.md) / [阶段 4](docs/12-backup-restore-foundation.md) | 保留当时事实的历史报告 |
| [最小待办](docs/13-time-todo-foundation.md) | 当前业务、协议 2、schema 5、备份兼容与实测 |
| 本地 docs/03、04、05、environment-report 和原始证据 | 环境专用，只留本地 |

尚未完成完整时间管理、五领域产品或客户端；列表暂不分页，全部历史与幂等结果保留，暂不压缩或回收。没有 TLS 部署平台、复杂合并、多租户、调度提醒、加密/云备份或断电可靠性验证。
