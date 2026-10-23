# Personal Hub

个人自托管管理系统，采用 Rust 模块化单体方向。最终包含时间、财务、资料、邮件、密码库五个内置领域，并支持终端离线与联网同步；详细需求见[产品范围](docs/01-product-scope.md)。

**阶段 2 最小持久化已完成并验收（2026-10-23）**：在阶段 1 的单个 Cargo 二进制 package 中接入 SQLite 文件数据库、启动迁移、数据库路径配置和阻塞任务中的存储访问。22 项测试及真实进程验收覆盖 CRUD、事务和迁移回滚、升级与跨进程数据保留。实现和实测结果见[持久化底座报告](docs/09-persistence-foundation.md)。阶段 0 环境报告和原始证据继续保留在本地；[阶段 1 服务器报告](docs/08-server-foundation.md)作为历史记录随源码保留。

## 在 Windows PowerShell 启动

目标 WSL 发行版为 `Project`，项目在 `/root/Project`，当前用户为 root。以下命令可从任意 Windows 工作目录执行；`--cd` 显式固定服务的启动工作目录，因此默认数据库始终定位到 `/root/Project/data/personal-hub.sqlite3`。

```powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo run --locked
```

未设置 `PERSONAL_HUB_BIND` 时默认监听 `127.0.0.1:3000`。首次构建需要网络，之后复用 Cargo 缓存；SQLite 随依赖编译，无须安装数据库服务。程序先检查配置、打开数据库并完成迁移，再输出 `database ready path=... schema_version=2` 和 `HTTP server listening address=127.0.0.1:3000`。

在另一个 PowerShell 终端验证：

```powershell
wsl.exe -d Project -- curl --noproxy '*' -fsS -i http://127.0.0.1:3000/health
```

应返回 HTTP 200、`Content-Type: application/json`，响应体精确为：

```json
{"status":"ok"}
```

回到启动服务的终端按 **Ctrl+C**。服务记录 `Ctrl+C received; shutting down` 和 `Personal Hub stopped` 后正常退出，`$LASTEXITCODE` 为 `0`。再次执行启动命令会复用同一数据库。无需安装 Windows 原生 Rust 或 WSL 内的 Codex CLI。

## 在 WSL 中启动

进入 `Project` 发行版后：

```bash
cd /root/Project
./scripts/dev-env.sh cargo run --locked
```

此时默认数据库同样为 `/root/Project/data/personal-hub.sqlite3`。另一个该发行版的终端检查：

```bash
curl --noproxy '*' -fsS -i http://127.0.0.1:3000/health
```

在启动终端按 Ctrl+C 关闭，退出码为 0。所有本地 HTTP 检查均显式绕过代理。`/health` 仍是进程存活检查，响应协议不变，也不承诺持续探测存储健康。

## 配置数据库

`PERSONAL_HUB_DB_PATH` 接受 **WSL/Linux 文件路径**，不是 Windows 盘符路径或 SQLite 连接 URL。

| 配置 | 行为 |
|---|---|
| 未设置 | 使用启动工作目录下的 `data/personal-hub.sqlite3` |
| 相对路径 | 以**进程启动时的工作目录**为基准，不以二进制文件位置为基准 |
| 绝对路径 | 使用指定位置，不依赖调用者工作目录；推荐部署时使用 |
| 含空格的路径 | 保留路径原样；在命令行将整个环境变量赋值作为一个参数传入 |
| 缺失的父目录 | 自动递归创建；父目录不可用时明确失败 |
| 已有文件 | 不截断、不删除；校验 SQLite 完整性、应用标识和版本后复用或升级 |
| 无效配置或数据库 | 空值、全空白、非 Unicode、NUL、目录路径、`:memory:`、`file:` URI、损坏文件及不兼容版本均失败，不回退其他路径或内存数据库 |

Windows PowerShell 中为单次启动同时指定数据库和监听端口；路径含空格也可直接使用：

```powershell
$dbPath = '/root/Project/data/personal hub.sqlite3'
wsl.exe -d Project --cd /root/Project -- env "PERSONAL_HUB_DB_PATH=$dbPath" PERSONAL_HUB_BIND=127.0.0.1:3100 /root/Project/scripts/dev-env.sh cargo run --locked
```

WSL 中对应命令：

```bash
cd /root/Project
PERSONAL_HUB_DB_PATH='/root/Project/data/personal hub.sqlite3' PERSONAL_HUB_BIND=127.0.0.1:3100 ./scripts/dev-env.sh cargo run --locked
```

两条命令均使用 `/root/Project/data/personal hub.sqlite3`；它与默认文件是两个不同的数据库。重启时沿用相同路径即可复用。检查配置端口：

```powershell
wsl.exe -d Project -- curl --noproxy '*' -fsS -i http://127.0.0.1:3100/health
```

数据库打开、初始化或迁移失败会记录路径、操作和错误原因，退出码为 `1`，不会启动 HTTP 监听。程序不会通过删库重建恢复；保留原文件供排查。路径和版本会进入日志，数据内容与完整环境变量不会进入正常运行日志。

迁移 SQL 随二进制嵌入，启动时依版本顺序执行；当前版本为 `2`，已完成版本不会重跑。所有待执行迁移及版本记录在一个事务中提交，失败整体回滚。`_storage_probe` 是内部验收表，正常启动保持空表，不自动写入演示记录；没有对外 CRUD 接口。增删改查仅由测试和验收辅助进程操作临时数据库。

## 配置监听地址

`PERSONAL_HUB_BIND` 的语义保持阶段 1 不变：数字 IP 和端口，未设置时为 `127.0.0.1:3000`。显式空值、空白、主机名、URL、缺端口或端口超出 `0–65535` 均报错退出，不回退默认值。IPv6 使用 `[::1]:3000`；端口 `0` 由系统分配，日志显示实际地址。

仅调整端口的 Windows 命令：

```powershell
wsl.exe -d Project --cd /root/Project -- env PERSONAL_HUB_BIND=127.0.0.1:3100 /root/Project/scripts/dev-env.sh cargo run --locked
```

程序只读进程环境，**不自动加载 `.env`**。配置无效时指出变量名与预期格式；端口占用错误包含地址和操作系统原因，退出码均为 `1`。日志输出到 stderr，带 UTC 时间戳与 INFO/ERROR 级别。

## 检查与验收

Windows PowerShell 一条命令运行格式检查、Clippy、22 项测试、实际构建和完整进程验收：

```powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
```

WSL 中可从任意目录运行：

```bash
/root/Project/scripts/check-server.sh
```

验收使用已有的 `sqlite3` CLI、curl 和 timeout；缺失工具时明确报错，不自动安装。服务运行本身不依赖 sqlite3 CLI。目标环境已确认具备这些工具。

脚本覆盖新库初始化、重复启动、实际跨进程记录保留、含空格的相对/绝对路径、旧库升级、迁移冲突、无效配置、目录/父文件/损坏文件、未知及未来版本；回归健康响应、404/405、默认和自定义监听、端口占用及 SIGINT 退出。单元测试进一步核对 CRUD、事务和多步迁移失败后磁盘中的实际结果。

所有测试数据库均位于独立临时目录。默认数据库配置测试也在**临时启动工作目录**中运行，其他进程显式传入临时数据库路径，不写入项目默认数据位置或用户已有数据库。退出时只停止本次创建的进程，并清理临时数据库、侧文件和目录。运行前确保 `127.0.0.1:3000` 可用；脚本不会停止其他已占用端口的进程。

也可分别检查（Windows PowerShell）：

```powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo fmt --check
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo clippy --all-targets --locked -- -D warnings
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo test --locked
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh cargo build --locked
```

WSL 中在 `/root/Project` 执行相同的 `./scripts/dev-env.sh cargo ...` 命令即可。

环境自检仅在诊断工具链或下载问题时使用：

```powershell
wsl.exe -d Project -- /root/Project/scripts/check-environment.sh
```

[dev-env.sh](scripts/dev-env.sh) 仅为当前子进程补充原有代理默认值和用户工具路径，保留调用者环境并透传参数、信号和退出码。[check-environment.sh](scripts/check-environment.sh) 需要网络，使用并清理临时 crate、下载缓存和构建目录；日常项目验收使用 `check-server.sh`。

## 源码与交付边界

| 位置 | 职责 |
|---|---|
| `src/main.rs` | 日志、配置、存储初始化、HTTP 生命周期及退出 |
| `src/config.rs` | 监听与数据库路径解析 |
| `src/http.rs` | 唯一的 HTTP 接口 GET /health 及路由测试 |
| `src/storage.rs` | SQLite 文件打开、迁移、阻塞任务连接访问与关闭 |
| `src/storage/tests.rs` | 独立临时数据库的存储和迁移验证 |
| `migrations/` | 顺序版本 SQL，目前只有内部验收表 |
| `scripts/check-server.sh` | 可重复执行的阶段 1、2 验收入口 |

继续使用单个 Cargo package；没有实现五个业务领域、设备身份、同步、客户端、插件运行时或完整备份系统。没有隐藏服务测试模式或未经认证的存储 HTTP 接口。

保留二进制项目的 `Cargo.lock`。`.gitignore` 排除构建产物、本地配置和凭据、默认 data 目录、数据库及其日志/侧文件、备份、运行日志、原始交接 ZIP 和 Windows 下载元数据；迁移 SQL 和服务器/持久化报告随源码保留；原始环境证据、阶段 0 环境报告和环境专用交接文档只留本地，不跟踪上传。自定义数据库建议也放在 data 目录；若选择项目内无常见数据库后缀的其他位置，交付源码前为该位置补充忽略规则。当前使用 WSL 内 Git 管理版本，私有远端为 [orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)，SSH 地址为 `git@github.com:orionvoss/personal-hub.git`。`main` 保持验收通过的版本，开发使用短期任务分支；同步、提交和推送流程见 [Git 协作约定](docs/10-git-workflow.md)。

## 文档索引

| 文档 | 用途 |
|---|---|
| [AGENTS.md](AGENTS.md) | 环境保护和协作约定；历史阶段范围由本次明确授权更新 |
| [产品范围](docs/01-product-scope.md) | 五个核心领域、公共能力和暂缓需求 |
| [架构建议](docs/02-architecture.md) | 模块化单体、模块边界和跨模块协作 |
| 本地：`docs/03-wsl-template.md` | 含环境配置的历史模板，不上传 |
| 本地：`docs/04-environment-discovery.md` | 环境专用巡检资料，不上传 |
| 本地：`docs/05-environment-setup.md` | 环境专用交接资料，不上传 |
| [阶段路线图](docs/06-phase-one.md) | 阶段 0、1、2 已完成；阶段 3、4 待实施 |
| [安全边界与报告模板](docs/07-safety-and-report.md) | 数据保护和报告格式参考 |
| 本地：`docs/environment-report-2026-10-23.md` | 阶段 0 报告与原始证据，不上传 |
| [服务器底座报告](docs/08-server-foundation.md) | 阶段 1 实现与验收，历史记录 |
| [持久化底座报告](docs/09-persistence-foundation.md) | 阶段 2 存储、路径、迁移、测试与剩余事项 |
| [Git 协作约定](docs/10-git-workflow.md) | 私有远端、分支、提交验收与同步流程 |
