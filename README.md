# Personal Hub

个人自托管管理系统，采用 Rust 模块化单体方向。最终包含时间、财务、资料、邮件、密码库五个内置领域，计划支持终端完整离线使用及联网同步；需求见[产品范围](docs/01-product-scope.md)。

**阶段 4 基本备份恢复已完成并验收（2026-10-23）**：运行中 SQLite 一致性备份、独立校验、新目录恢复、恢复后的设备失效与同步世代、两个模拟终端重建基线。29 项单元测试、15 项真实进程/HTTP 集成测试、严格静态检查及阶段 1/2 进程回归通过。实现、兼容变化和实际证据见[备份恢复报告](docs/12-backup-restore-foundation.md)。

单个 Cargo package、edition 2024、publish=false、Axum/Tokio、rusqlite bundled SQLite；当前数据库版本 **4**。阻塞文件/摘要/SQL/锁等待使用 spawn_blocking。同步记录仅为无敏感测试载体；尚未实现正式业务、客户端、完整备份平台或加密备份。阶段 0–3 报告保留当时事实。

## 构建、启动和设备管理

Windows PowerShell，从任意目录执行：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
wsl.exe -d Project --cd /root/Project -- install -d -m 700 credentials
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device add terminal-a credentials/terminal-a.header
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device add terminal-b credentials/terminal-b.header
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub
~~~

WSL：

~~~bash
cd /root/Project
./scripts/dev-env.sh cargo build --locked
install -d -m 700 credentials
./scripts/dev-env.sh target/debug/personal-hub device add terminal-a credentials/terminal-a.header
./scripts/dev-env.sh target/debug/personal-hub device add terminal-b credentials/terminal-b.header
./scripts/dev-env.sh target/debug/personal-hub
~~~

无参数启动服务器；cargo run --locked 也可使用。所有者通过本机操作系统账户授权/撤销，HTTP 没有登记或发放凭据入口。首次正常启动或 device add 初始化/迁移指定数据库；启动不生成设备或演示数据。

设备凭据只写入独占新建的 0600 请求头文件，数据库仅保存摘要，stdout/stderr 不打印令牌。curl 通过 --header @文件 读取；不要 cat、复制到命令行/URL、使用 curl -v/set -x 或提交 Git。重复 ID（含已撤销 ID）及已有输出路径拒绝覆盖。遗失凭据时撤销旧 ID，再登记新 ID；当前没有自动到期或找回。

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device revoke terminal-b
~~~

~~~bash
./scripts/dev-env.sh target/debug/personal-hub device revoke terminal-b
~~~

重复撤销成功，未知 ID 失败；撤销提交后新数据请求及缓存重试均返回 401。设备管理可在服务运行期间使用。所有管理命令与服务必须指向同一 PERSONAL_HUB_DB_PATH；设备管理沿用正常配置解析。

另一个 Windows PowerShell 进程：

~~~powershell
wsl.exe -d Project -- curl --noproxy '*' -fsS -i http://127.0.0.1:3000/health
wsl.exe -d Project -- curl --noproxy '*' --fail-with-body --silent --show-error --header '@/root/Project/credentials/terminal-a.header' http://127.0.0.1:3000/devices/me
~~~

WSL：

~~~bash
curl --noproxy '*' -fsS -i http://127.0.0.1:3000/health
curl --noproxy '*' --fail-with-body --silent --show-error \
  --header @/root/Project/credentials/terminal-a.header http://127.0.0.1:3000/devices/me
~~~

/health 保持 HTTP 200、application/json、精确 15 字节 {"status":"ok"}。/devices/me 返回 device_id、acknowledged_cursor、sync_generation、baseline_required，不需要世代头。其余数据接口都需要认证。

前台 Ctrl+C 正常关闭并退出 0；配置、数据库或监听失败退出 1，且不宣布 HTTP 就绪。启动先验证配置、打开/迁移数据库，再监听；重复启动保留同步世代。日志记录路径、版本和生命周期，不记录记录正文、凭据或摘要。

## 本机备份、校验和恢复

正式入口：

~~~text
personal-hub backup create <existing-db> <new-backup-directory>
personal-hub backup check <backup-directory>
personal-hub backup restore <backup-directory> <new-restore-directory>
~~~

参数均为 WSL/Linux 文件系统路径，相对路径按命令启动目录解析，支持空格。来源必须已经存在，不能是 SQLite URI 或内存库。备份/恢复目标必须明确命名一个尚不存在的目录（末尾不带 /，不用 . 或 ..），父目录须已存在；已有文件、目录、符号链接、悬空链接及来源别名冲突均拒绝。恢复结果为 <new-restore-directory>/database.sqlite3，不自动覆盖、切换或停止现有服务。

create 使用 SQLite Backup API，在第一笔成功读取时固定一个完整已提交的快照；时点不保证是命令开始瞬间。包含 WAL 中的已提交状态，不普通复制运行中主文件，也不切换来源的日志模式。DELETE 模式下快照读取期间可能短暂阻塞写入；WAL 模式可继续提交。读锁最多等待 5 秒，Backup API 分步复制上限 30 秒、锁重试期限 5 秒。

制品目录为 0700，固定的 database.sqlite3 和 manifest.json 为 0600（umask 可进一步收紧）；摘要用于损坏检测，不是加密、签名或来源认证。包含数据库全部状态和必要元信息，**不包含明文凭据文件、SSH、代理、环境文件或其他机器资料**。当前格式版本 1 仅支持本应用 schema 4；v3 库先由正常服务器或设备管理入口升级，备份命令本身不迁移来源。

check 和 restore 忽略 PERSONAL_HUB_DB_PATH/PERSONAL_HUB_BIND，不打开默认数据库。检查在私有副本上只读核对清单、长度/SHA-256、标识、完整 schema、SQLite 完整性、外键、版本/日志/幂等/进度一致性；不迁移或修复备份原件。恢复实际使用的正是已验证的私有副本。

输出先在同父目录的 .personal-hub-pending-* 中准备，校验并同步后用拒绝覆盖的原子重命名发布；退出 0 才表示命令确认成功。普通失败清理本次临时目录；强制终止可留下 0700 隐藏目录，不能被 check 当成正式备份。重命名后、成功退出前中断，或父目录同步失败，可能已存在完整最终制品：先检查指定目标，不覆盖重试。正常进程验收不等于断电/硬件故障可靠性验证。

以下是所有者选定已有来源后的使用示例；每次更换新的目标名。本轮实际验收只使用 /tmp 中独立的临时数据库，没有运行这些针对默认路径的示例。

Windows PowerShell：

~~~powershell
$sourceDb = '/root/Project/data/personal-hub.sqlite3' # 按实际运行实例选择已有来源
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

WSL：

~~~bash
cd /root/Project
source_db='/root/Project/data/personal-hub.sqlite3' # 按实际运行实例选择已有来源
backup_dir='/root/Project/backups/manual-001'
restore_dir='/root/Project/restores/recovery-001'
install -d -m 700 backups restores credentials
./scripts/dev-env.sh target/debug/personal-hub backup create "$source_db" "$backup_dir"
./scripts/dev-env.sh target/debug/personal-hub backup check "$backup_dir"
./scripts/dev-env.sh target/debug/personal-hub backup restore "$backup_dir" "$restore_dir"
restored_db="$restore_dir/database.sqlite3"
PERSONAL_HUB_DB_PATH="$restored_db" ./scripts/dev-env.sh target/debug/personal-hub device add restored-a credentials/restored-a.header
PERSONAL_HUB_DB_PATH="$restored_db" ./scripts/dev-env.sh target/debug/personal-hub device add restored-b credentials/restored-b.header
PERSONAL_HUB_DB_PATH="$restored_db" PERSONAL_HUB_BIND=127.0.0.1:3100 ./scripts/dev-env.sh target/debug/personal-hub
~~~

原备份可重复恢复到另一个新目录，每次产生不同同步世代。恢复后的记录、版本、删除标记、变更序号和旧幂等历史对应备份时点；备份之后的修改无法凭空恢复。恢复旧快照带来的时点回退，与旧终端静默覆盖或复活记录是不同情况。

## 恢复后的重新授权和同步

正式恢复替换 sync_generation，保留该次来源备份和旧世代信息，撤销全部原设备并将其确认游标清零。原设备 ID 保留，不能重新启用；使用上面的全新设备 ID 和凭据文件。包括备份之后才被撤销的旧凭据，在恢复实例里也一律失效；不能通过旧幂等缓存读取内容。

新设备先访问 /devices/me，明确取得并固定 sync_generation。所有 /sync/push、/sync/changes、/sync/ack 都必须带：

~~~text
X-Personal-Hub-Generation: <sync_generation>
~~~

缺失返回 400 sync_generation_required；格式无效/重复头返回 400 invalid_sync_generation；旧世代返回 409 sync_generation_mismatch。认证先于世代检查，世代检查先于游标、版本及幂等缓存。即使 after/cursor/base_version 数值碰巧合法，也不能混用世代。阶段 3 客户端必须更新，不自动猜测、自动切换世代或重发旧队列。

恢复实例中新授权设备的 baseline_required=true、acknowledged_cursor=0。两个终端各自建立**新的本地基线**：

1. 使用本设备的凭据读取 /devices/me，记录其世代；旧本地快照、游标及待重试队列不能直接沿用。
2. GET /sync/changes?after=0&limit=100，携带世代头。可靠应用/持久保存返回变更（含删除标记）后，POST /sync/ack 确认实际应用的 next_cursor。
3. 下一页使用已确认的 next_cursor。基线期间服务拒绝跳页及确认尚未投递的进度；响应丢失可重拉尚未确认的页。
4. 持续到恢复快照尾部并确认，baseline_required 才会解除；空历史也须拉取空页并确认 0。实际终端应继续拉完 has_more 的页。
5. 此后使用新 request_id 和已拉取的服务器版本提交。冲突保持 409，删除 ID 不复活，同键同内容重试仍幂等。正常进程重启保留世代、凭据、新缓存和进度。

另一个 PowerShell 进程可先读取当前身份（不打印凭据）：

~~~powershell
$me = wsl.exe -d Project -- curl --noproxy '*' --fail-with-body --silent --show-error --header '@/root/Project/credentials/restored-a.header' http://127.0.0.1:3100/devices/me | ConvertFrom-Json
$generation = $me.sync_generation
$page = wsl.exe -d Project -- curl --noproxy '*' --fail-with-body --silent --show-error --header '@/root/Project/credentials/restored-a.header' --header "X-Personal-Hub-Generation: $generation" 'http://127.0.0.1:3100/sync/changes?after=0&limit=100' | ConvertFrom-Json
# 先在终端可靠应用并保存 $page.changes，再确认；不要只取 high_watermark 跳过页面。
$cursor = $page.next_cursor
wsl.exe -d Project -- curl --noproxy '*' --fail-with-body --silent --show-error --header '@/root/Project/credentials/restored-a.header' --header "X-Personal-Hub-Generation: $generation" --json ('{"cursor":' + $cursor + '}') http://127.0.0.1:3100/sync/ack
~~~

这只是协议操作示例，不构成完整客户端。WSL 可用相同 curl 参数：先调用 /devices/me，明确保存返回的世代到 generation，再逐页拉取和确认。例如：

~~~bash
curl --noproxy '*' --fail-with-body --silent --show-error \
  --header @/root/Project/credentials/restored-a.header http://127.0.0.1:3100/devices/me
# 将本设备 /devices/me 返回的公开 sync_generation 输入到变量，不能自动采纳不同历史。
read -r generation
curl --noproxy '*' --fail-with-body --silent --show-error \
  --header @/root/Project/credentials/restored-a.header \
  --header "X-Personal-Hub-Generation: $generation" \
  --output /root/Project/credentials/restored-a-page.json \
  'http://127.0.0.1:3100/sync/changes?after=0&limit=100'
# 将页面应用并可靠保存后，把实际 next_cursor 输入到 cursor，再确认。
read -r cursor
curl --noproxy '*' --fail-with-body --silent --show-error \
  --header @/root/Project/credentials/restored-a.header \
  --header "X-Personal-Hub-Generation: $generation" \
  --json "{\"cursor\":$cursor}" http://127.0.0.1:3100/sync/ack
~~~

页面文件属于本地制品，放在 0700 credentials/ 内，不提交或打印记录正文。每个模拟终端独立固定世代及确认进度，完整可重复演示见下一节。

## 两个模拟终端和完整验收

阶段 4 的独立验收从新 Windows 进程运行：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync backup_restore -- --nocapture
~~~

WSL：

~~~bash
cd /root/Project
./scripts/dev-env.sh cargo test --locked --test device_sync backup_restore -- --nocapture
~~~

它实际创建服务、备份和两个恢复实例，重新授权 A/B，逐页拉取并确认基线，验证新建、修改、冲突、重试、删除与真实新 PID 重启；还覆盖 WAL 并发快照、旧世代拒绝、I/O/锁失败和中断。仅使用独立临时数据库和无敏感记录，自动清理服务、凭据、备份及侧文件。原阶段 3 演示仍可用 two_terminals_sync_exact_content_conflicts_idempotency_and_tombstones 这一测试名运行；已更新为固定世代的模拟终端。

完整验收（阶段 1–4）：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

~~~bash
/root/Project/scripts/check-server.sh
~~~

入口执行 cargo fmt --check、cargo clippy --all-targets --locked -- -D warnings、cargo test --locked -- --nocapture、实际构建和进程回归。当前 29 项单元测试和 15 项集成测试全过；CLI/HTTP/独立 SQL 均实际执行，使用现有 sqlite3 CLI、curl、timeout、kill、Bash，不自动安装。

测试覆盖精确健康协议、404/405、监听和路径、配置及打开失败、v1/v2/v3 升级、未知版本拒绝、迁移整体回滚、设备认证与撤销、版本/幂等/删除/分页、备份及恢复。数据库都在自建临时目录，默认路径回归也在临时工作目录；不写项目 data。curl 显式 --noproxy '*'。只停止自身创建的服务，清理全部测试临时文件；被占用的 3000 端口报告错误，不停止其他服务。

也可单独运行：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo fmt --check
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo clippy --all-targets --locked -- -D warnings
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
~~~

## 配置、迁移和交付边界

| 配置 | 语义 |
|---|---|
| PERSONAL_HUB_DB_PATH 未设置 | 启动工作目录下 data/personal-hub.sqlite3 |
| 相对路径 / 含空格 | 按进程启动目录解析，保留完整路径 |
| 已有文件 / 缺失父目录 | 正常启动复用并验证/迁移已有库，自动创建缺失父目录 |
| 无效数据库配置 | 空白、非 Unicode、NUL、目录、:memory:、file: URI、损坏/不兼容库均失败，不回退 |
| PERSONAL_HUB_BIND 未设置 | 127.0.0.1:3000 |
| 显式监听 | 数字 IP:端口；IPv6 用 [::1]:3000；端口 0 自动分配，日志记录地址 |
| 无效监听 | 空白、主机名、URL、缺端口、越界、非 Unicode 等失败 |
| 配置来源 | 只读取进程环境，不自动加载 .env |
| backup 子命令 | 全部使用显式参数，绕过上述服务配置，不打开默认库 |

正常启动追加迁移 4，v3 及更早受支持库保留记录、设备和同步状态；迁移 1、2、3 原样保留。待执行 SQL 和版本推进在一个事务中完成，失败整体回滚；重复启动不重跑，未知版本拒绝。_storage_probe 仍是内部验收表。备份校验不会走启动迁移。

私有仓库：[orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)，origin 为 git@github.com:orionvoss/personal-hub.git。只在 WSL /root/Project 使用 Git；任务分支验收后按[Git 工作流](docs/10-git-workflow.md)同步 main。dev-env.sh 只给子进程补充既有工具路径/代理默认值，不修改全局设置，无需 Windows Rust 或 WSL Codex CLI。

Git 只上传源码、迁移、Cargo.lock、必要脚本及产品/架构/运行/验收文档。data、credentials、backups、restores、备份 manifest.json、数据库/侧文件、隐藏临时制品、target、日志、原 ZIP 及环境资料均留本地并忽略；自定义输出仍须逐项审核 staged，不能仅依靠忽略规则。

| 文档 | 用途 |
|---|---|
| [AGENTS.md](AGENTS.md) | 环境保护与协作，阶段范围以当前授权为准 |
| [产品范围](docs/01-product-scope.md) / [架构](docs/02-architecture.md) | 产品方向和模块边界 |
| [路线图](docs/06-phase-one.md) / [安全边界](docs/07-safety-and-report.md) | 阶段验收和数据保护 |
| [阶段 1](docs/08-server-foundation.md) / [阶段 2](docs/09-persistence-foundation.md) / [阶段 3](docs/11-device-sync-foundation.md) | 历史报告，保留当时版本/协议和证据 |
| [阶段 4](docs/12-backup-restore-foundation.md) | 当前备份格式、恢复安全、协议变化与实测 |
| 本地 docs/03、04、05、environment-report 和原始证据 | 机器专用资料，只留本地 |

下一步为时间领域最小待办，须后续明确实施；本轮没有顺带开发业务、插件运行时或部署平台。
