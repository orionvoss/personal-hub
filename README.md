# Personal Hub

个人自托管管理系统，采用 Rust 模块化单体方向。最终包含时间、财务、资料、邮件、密码库五个内置领域，计划支持终端完整离线使用及联网同步；具体需求见[产品范围](docs/01-product-scope.md)。

**阶段 3 最小设备与同步底座已完成并验收（2026-10-23）**：所有者本机设备授权/撤销、认证 HTTP 同步、版本冲突、持久化幂等、序号分页、删除传播和确认游标。23 项单元测试、8 项真实 HTTP 集成测试及既有进程回归通过。方案、错误语义、事务和重启证据见[阶段 3 报告](docs/11-device-sync-foundation.md)。

沿用单个 Cargo package、edition 2024、publish=false、Axum/Tokio、rusqlite bundled SQLite 与 spawn_blocking。当前数据库版本为 3。同步载体只用于无敏感测试文本；未实现正式业务领域、客户端或备份恢复。阶段 0、1、2 的报告及证据保留历史事实。

## 初始化与授权设备

所有者通过服务器本机操作系统账户运行管理命令。HTTP 没有初始化或登记入口，未认证远程请求不能抢先成为所有者。正常服务启动不自动创建设备或演示记录。

Windows PowerShell，从任意目录执行：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
wsl.exe -d Project --cd /root/Project -- install -d -m 700 credentials
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device add terminal-a credentials/terminal-a.header
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device add terminal-b credentials/terminal-b.header
~~~

WSL 对应命令：

~~~bash
cd /root/Project
./scripts/dev-env.sh cargo build --locked
install -d -m 700 credentials
./scripts/dev-env.sh target/debug/personal-hub device add terminal-a credentials/terminal-a.header
./scripts/dev-env.sh target/debug/personal-hub device add terminal-b credentials/terminal-b.header
~~~

首次 add 会初始化并迁移数据库。设备独立随机凭据仅写入新建的 0600 请求头文件，终端输出不展示令牌。数据库只保存 SHA-256 摘要，通过恒时比较验证。每个终端只持有自己的凭据；设备身份从验证成功的凭据取得，请求体不能指定身份。

文件直接用于 curl --header @路径，不要 cat、复制到命令行、写进 URL、开启 curl -v/set -x 或提交到 Git。credentials/ 已被忽略。重复 ID（含已撤销 ID）或已有文件路径会明确失败，不覆盖原设备或文件。遗失凭据时撤销原 ID，再用新 ID 登记；当前没有自动到期或明文找回。

停用设备时在服务器本机执行：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh target/debug/personal-hub device revoke terminal-b
~~~

~~~bash
cd /root/Project
./scripts/dev-env.sh target/debug/personal-hub device revoke terminal-b
~~~

重复撤销成功，未知 ID 失败。撤销提交后的新数据请求（含幂等重试）统一返回 401。管理命令可在服务运行期间使用，与同步事务按数据库锁串行。

## 启动和验证

Windows PowerShell：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo run --locked
~~~

WSL：

~~~bash
cd /root/Project
./scripts/dev-env.sh cargo run --locked
~~~

无参数仍启动 HTTP 服务，默认监听 127.0.0.1:3000；默认数据库为启动工作目录下 data/personal-hub.sqlite3。程序先验证配置、打开/迁移数据库，再记录 database ready ... schema_version=3 和 HTTP server listening。SQLite 随依赖编译，无需数据库服务。

另一 Windows PowerShell 进程检查：

~~~powershell
wsl.exe -d Project -- curl --noproxy '*' -fsS -i http://127.0.0.1:3000/health
wsl.exe -d Project -- curl --noproxy '*' --fail-with-body --silent --show-error --header '@/root/Project/credentials/terminal-a.header' http://127.0.0.1:3000/devices/me
~~~

WSL：

~~~bash
curl --noproxy '*' -fsS -i http://127.0.0.1:3000/health
curl --noproxy '*' --fail-with-body --silent --show-error \
  --header @/root/Project/credentials/terminal-a.header \
  http://127.0.0.1:3000/devices/me
~~~

/health 保持 HTTP 200、Content-Type: application/json，精确 15 字节响应：

~~~json
{"status":"ok"}
~~~

/devices/me 返回认证设备的 device_id 和持久化 acknowledged_cursor；无凭据、错误凭据、已撤销凭据均返回 401。所有数据接口必须认证，/health 继续只检查进程存活。

前台按 **Ctrl+C** 正常关闭，出现 Ctrl+C received; shutting down 和 Personal Hub stopped，退出码 0。配置、数据库打开/迁移和端口占用错误退出 1，不删除重建数据库，也不提供未就绪的 HTTP 服务。重启沿用同一路径即可保留状态。

## 两个模拟终端演示

从新 Windows 进程执行以下独立演示；它创建自己的临时数据库和设备，自动启动真实服务器、发出 curl HTTP 请求，并在退出时停止服务、删除临时凭据与数据库，不接触上面初始化的实际数据：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked --test device_sync two_terminals_sync_exact_content_conflicts_idempotency_and_tombstones -- --exact --nocapture
~~~

WSL：

~~~bash
cd /root/Project
./scripts/dev-env.sh cargo test --locked --test device_sync \
  two_terminals_sync_exact_content_conflicts_idempotency_and_tombstones -- --exact --nocapture
~~~

演示实际验证 A 创建 → B 拉取 → B 修改 → A 拉取 → 同版本竞争与冲突 → 同键重试/不同内容拒绝 → 删除传播 → 旧终端无法复活，并独立读取 SQLite 核对内容、版本和变更条数。其他集成测试覆盖并发提交、分页、确认、撤销、真实失败回滚和新服务器进程保留。

已授权设备也可按以下 WSL 命令手工体验。请使用新记录 ID，或在可丢弃的数据库运行；只发送无敏感测试文本。所有调用显式绕过代理，凭据只从私有文件读取：

~~~bash
# A 创建，base_version=0；同一请求再次发送只重放结果。
curl --noproxy '*' --fail-with-body --silent --show-error \
  --header @/root/Project/credentials/terminal-a.header \
  --json '{"request_id":"example-a-create","record_id":"example-1","base_version":0,"operation":{"type":"put","content":"test from A"}}' \
  http://127.0.0.1:3000/sync/push

# B 按服务器序号拉取；使用响应 next_cursor 请求下一页。
curl --noproxy '*' --fail-with-body --silent --show-error \
  --header @/root/Project/credentials/terminal-b.header \
  'http://127.0.0.1:3000/sync/changes?after=0&limit=2'

# B 基于版本 1 修改。
curl --noproxy '*' --fail-with-body --silent --show-error \
  --header @/root/Project/credentials/terminal-b.header \
  --json '{"request_id":"example-b-change","record_id":"example-1","base_version":1,"operation":{"type":"put","content":"test changed by B"}}' \
  http://127.0.0.1:3000/sync/push

# A 读取完整历史，再基于当前版本 2 删除。
curl --noproxy '*' --fail-with-body --silent --show-error \
  --header @/root/Project/credentials/terminal-a.header \
  'http://127.0.0.1:3000/sync/changes?after=0&limit=100'
curl --noproxy '*' --fail-with-body --silent --show-error \
  --header @/root/Project/credentials/terminal-a.header \
  --json '{"request_id":"example-a-delete","record_id":"example-1","base_version":2,"operation":{"type":"delete"}}' \
  http://127.0.0.1:3000/sync/push
~~~

如果前面已撤销 terminal-b，B 请求会返回 401；需要继续使用时以新 ID 登记并使用新的文件。冲突返回 409 及 current 信息，不覆盖现有内容；删除后记录 ID 保留标记，旧版本和 base_version=0 都不能复活它。

GET /sync/changes 的 after 默认为 0，limit 默认为 100、范围 1–200。严格按 sequence 升序，下一页使用 next_cursor，不能以 high_watermark 跳过未返回的页。空结果保持原游标。终端本地持久应用后，用 POST /sync/ack 提交 {"cursor":实际已应用的序号}；重复确认有效，倒退确认返回 409。拉取本身不推进确认；重启可通过 /devices/me 读回 acknowledged_cursor。完整接口、幂等缓存和错误语义见[协议报告](docs/11-device-sync-foundation.md)。

## 数据库与监听配置

| 配置 | 语义 |
|---|---|
| PERSONAL_HUB_DB_PATH 未设置 | 启动工作目录下 data/personal-hub.sqlite3 |
| 相对数据库路径 | 按进程启动工作目录解析，不按二进制位置解析 |
| 绝对路径 / 含空格 | 使用 WSL/Linux 文件路径并完整保留；推荐部署使用固定绝对路径 |
| 缺失父目录 / 已有文件 | 自动创建父目录；已有库非截断打开，验证标识、schema 和版本后复用/升级 |
| 无效数据库配置 | 空白、非 Unicode、NUL、目录、:memory:、file: URI、损坏文件、不兼容版本均失败，不回退 |
| PERSONAL_HUB_BIND 未设置 | 127.0.0.1:3000 |
| 显式监听 | 数字 IP:端口；IPv6 用 [::1]:3000；端口 0 由系统分配，日志记录实际地址 |
| 无效监听 | 空白、主机名、URL、缺端口、越界、非 Unicode 等失败 |
| 配置来源 | 只读当前进程环境，不自动加载 .env |

数据库路径是 Linux 路径，不是 Windows 盘符或 SQLite URL。为管理命令和服务器指定相同数据库；以下为含空格绝对路径的 Windows 用法：

~~~powershell
$dbPath = '/root/Project/data/personal hub.sqlite3'
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$dbPath" /root/Project/scripts/dev-env.sh target/debug/personal-hub device add other-device credentials/other-device.header
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$dbPath" PERSONAL_HUB_BIND=127.0.0.1:3100 /root/Project/scripts/dev-env.sh cargo run --locked
~~~

WSL：

~~~bash
cd /root/Project
PERSONAL_HUB_DB_PATH='/root/Project/data/personal hub.sqlite3' \
  ./scripts/dev-env.sh target/debug/personal-hub device add other-device credentials/other-device.header
PERSONAL_HUB_DB_PATH='/root/Project/data/personal hub.sqlite3' PERSONAL_HUB_BIND=127.0.0.1:3100 \
  ./scripts/dev-env.sh cargo run --locked
~~~

迁移 SQL 嵌入二进制，现有 v2 库原位升级为 v3；旧记录保留，版本 1、2 迁移原样保留。所有待执行迁移及版本推进在一个事务内完成；重复启动不重跑，未知版本拒绝，失败整体回滚。_storage_probe 仍是内部验收表。路径、版本和生命周期进入日志，数据内容及凭据不进入正常日志。

## 完整验收

Windows PowerShell：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

WSL，可从任意目录执行：

~~~bash
/root/Project/scripts/check-server.sh
~~~

入口依次执行 cargo fmt --check、cargo clippy --all-targets --locked -- -D warnings、cargo test --locked（显示不含凭据的证据）、实际构建，以及阶段 1、2 的完整进程回归。当前 23 项单元测试和 8 项集成测试全部通过。验收辅助工具为现有 sqlite3 CLI、curl、timeout、kill；不自动安装。

新增验收使用真实进程和 HTTP，验证授权/撤销、伪造身份拒绝、两终端同步、并发冲突、持久幂等、删除标记、分页边界、确认游标、SQL 中途失败的实际全表回滚、v2 升级和迁移失败，以及新 PID 重启后的状态。旧验收继续覆盖精确健康响应、404/405、监听/路径、错误退出和 SIGINT。

测试全用独立临时数据库和 0600 模拟凭据文件；默认路径回归也在临时启动工作目录运行，不写项目 data 或用户数据库。所有本地 HTTP 检查带 --noproxy '*'。只停止本次创建的服务并清理临时目录、数据库、侧文件和凭据。3000 端口被其他服务占用时报告错误，不停止其他进程。

也可分别执行：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo fmt --check
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo clippy --all-targets --locked -- -D warnings
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
~~~

WSL 中在 /root/Project 使用相同的 ./scripts/dev-env.sh cargo ... 命令。无需 Windows 原生 Rust，也不需要 WSL 内的 Codex CLI。dev-env.sh 仅为当前子进程补充现有代理默认值和工具路径，保留调用者设置。check-environment.sh 只用于工具链/网络诊断，日常使用 check-server.sh。

## 交付边界和文档

保留 Cargo.lock。Git 只上传源码、迁移、必要脚本及产品/架构/运行/验收文档。data、credentials、数据库/侧文件、备份、target、原始 ZIP、运行日志及本地环境资料留在本地并忽略；提交前仍需逐项审核 staged 文件。自定义数据库应放 data 或已有数据库后缀位置，其他路径需补充忽略规则。

私有仓库：[orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)，origin 为 git@github.com:orionvoss/personal-hub.git；Git 在 WSL 的 /root/Project 使用。短期任务分支开发，验收后按[Git 协作约定](docs/10-git-workflow.md)合并并同步 main。

| 文档 | 用途 |
|---|---|
| [AGENTS.md](AGENTS.md) | 环境保护与协作，阶段范围以当前明确授权为准 |
| [产品范围](docs/01-product-scope.md) / [架构](docs/02-architecture.md) | 产品方向和模块边界 |
| [路线图](docs/06-phase-one.md) | 阶段 0–3 完成，阶段 4 及正式业务后续推进 |
| [安全边界](docs/07-safety-and-report.md) | 数据保护与报告约定 |
| [服务器报告](docs/08-server-foundation.md) / [持久化报告](docs/09-persistence-foundation.md) | 阶段 1、2 历史记录 |
| [Git 工作流](docs/10-git-workflow.md) | 远端、分支、验收和上传筛选 |
| [设备与同步报告](docs/11-device-sync-foundation.md) | 当前设备授权、协议、迁移、事务、实测与限制 |
| 本地 docs/03、04、05 及 environment-report-2026-10-23.md | 环境专用资料、阶段 0 报告与原始证据，不上传 |

后续路线为基本备份恢复，再实现时间领域最小待办。本阶段的回环 HTTP 测试底座尚不包括 TLS 部署、自动到期、历史回收或真实敏感数据保护能力。