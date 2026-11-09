# 阶段 1：最小可运行服务器

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

日期：2026-10-23（Asia/Hong_Kong，UTC+08:00）。

## 交付结果与范围

阶段 1 已完成并通过实际验收。项目在已有非空的 `/root/Project` 内使用 `cargo init --bin --vcs none --name personal-hub --edition 2024 .` 初始化，保留文档、脚本、交接 ZIP 和阶段 0 证据，没有创建 Git 仓库。

仅提供 HTTP 服务底座：默认本地监听、可配置地址、JSON 健康检查、生命周期日志、Ctrl+C 正常退出及可理解的失败退出。没有创建五个领域的空目录，没有引入数据库、同步协议、客户端、插件运行时或真实敏感数据，也没有访问 AccountingApp、cloud-mail 等旧仓库。

文档中“本轮以环境探索为主”等描述属于上一阶段。本次以用户明确授权的阶段 1 为实施范围；阶段 2–4 继续保持待实施。

## 环境复用与实现选择

先阅读 README、AGENTS 和全部 docs Markdown，再执行已有 `check-environment.sh`。实测 Rust/Cargo 1.99.1、fmt、Clippy、编译链接工具、代理访问和临时依赖下载均正常，无须安装或升级工具。目标仍为 Arch Linux / WSL2 `Project`，用户 root。

| 选择 | 依据 |
|---|---|
| 一个二进制 Cargo package，edition 2024，`publish = false` | 足够容纳当前入口、配置、路由和测试；避免提前拆 workspace，并防止误发布 crate |
| Axum 0.8.9 | 使用现成 HTTP 路由和 JSON 响应，避免手写 HTTP 解析；只启用 http1、json、tokio 所需功能 |
| Tokio 1.54.1 | 提供异步 TCP 和信号处理，与 Axum 服务入口配套；只声明所需运行时、宏、网络和信号功能 |
| Serde 1.0.229 | 用类型生成健康检查 JSON，响应格式由测试固定 |
| tracing 0.1.44 / tracing-subscriber 0.3.23 | 统一带时间、级别和上下文的日志；subscriber 仅启用 fmt，固定 INFO 级别，输出 stderr，不启用 ANSI |
| Tower 0.5.3（仅开发依赖） | 对真实路由服务调用 `oneshot`，验证状态码、响应头、完整响应体及路由边界 |

上述版本是本次实际解析、编译和测试的版本，并由 `Cargo.lock` 固定；Cargo.toml 使用兼容版本范围。`cargo run --locked` 和验收脚本防止运行时意外重解依赖。[Axum 的服务入口](https://docs.rs/axum/0.8.9/axum/serve/fn.serve.html)与[正常关闭接口](https://docs.rs/axum/0.8.9/axum/serve/struct.WithGracefulShutdown.html)足以满足当前范围，无须额外服务器抽象。

| 文件 | 职责 |
|---|---|
| `src/main.rs` | 初始化日志、加载配置、注册 SIGINT、绑定监听、运行服务及返回退出码 |
| `src/config.rs` | 从环境读取配置，以独立纯解析入口测试，避免修改全局环境 |
| `src/http.rs` | GET /health 和路由测试 |
| `scripts/check-server.sh` | 可重复运行的质量检查与真实进程验收，自动清理 |
| `Cargo.toml` / `Cargo.lock` / `.gitignore` | 单 package 定义、可复现的依赖解析和本地文件排除规则 |

## 配置与 HTTP 接口

| 项目 | 行为 |
|---|---|
| `PERSONAL_HUB_BIND` 未设置 | `127.0.0.1:3000` |
| 显式配置 | 数字 IPv4/IPv6 地址和端口，例如 `127.0.0.1:3100` 或 `[::1]:3000` |
| 端口 `0` | 允许 OS 分配空闲端口，日志输出最终实际绑定地址 |
| 无效配置 | 空值、空白、主机名、URL、缺端口、越界端口和非 Unicode 环境值均失败，不回退默认值 |
| 配置来源 | 进程环境；不自动读取 `.env`，不修改父进程环境 |
| `GET /health` | HTTP 200，`Content-Type: application/json`，精确 15 字节响应 `{"status":"ok"}` |
| 未知路径 / POST /health | 分别返回 404 / 405 |

目前健康检查只表示 HTTP 进程存活，不承诺尚未实现的存储、同步或领域能力。

## 日志、退出与信号

日志写入 stderr，带 UTC 时间戳（`Z`）、INFO/ERROR 级别和相关地址或错误上下文。

正常启动和关闭的实际日志消息为：

```text
INFO starting Personal Hub
INFO HTTP server listening address=127.0.0.1:3000
INFO Ctrl+C received; shutting down
INFO Personal Hub stopped
```

在监听日志输出前注册 Linux/WSL 的 SIGINT 接收器。Ctrl+C 触发 Axum 正常关闭，停止接收新连接并等待在途请求结束，进程返回 `0`。信号注册错误、配置错误或绑定失败返回 `1`，不会记录成功停止。

端口占用错误包含类似 `cannot bind HTTP listener to 127.0.0.1:3000: Address already in use (os error 98)` 的上下文；配置错误明确指出 `PERSONAL_HUB_BIND` 与期望格式，不转储完整环境或无效变量原文。

当前目标为 Linux/WSL，Windows 通过 `wsl.exe` 调用。未实现 systemd 服务安装或其他部署管理。

## 实际执行与验证结果

所有项目构建和 HTTP 检查均通过 Windows 桌面侧调用目标 WSL。完整使用命令见[README](../../README.md)。

| 检查 | 实际结果 |
|---|---|
| `cargo fmt --check` | 通过 |
| `cargo clippy --all-targets -- -D warnings` | 通过，无警告；脚本也通过带 `--locked` 的同项检查 |
| `cargo test` | 9 passed，0 failed；带 `--locked` 的重复验收同样通过 |
| `cargo build --locked` | 编译与链接通过 |
| 配置测试 | 默认值、自定义 IPv4、IPv6、端口 0、9 种无效字符串及非 Unicode 值均通过 |
| HTTP 路由测试 | 200 / JSON 类型 / 完整响应体、未知路径 404、POST 405 均通过 |
| 无效配置真实进程 | 5 例（错误文本、空值、主机名、越界端口、非 Unicode 值）均返回 1，错误含配置变量名 |
| 默认地址真实进程 | `127.0.0.1:3000`，GET /health 返回 200、application/json、精确 JSON |
| 端口占用真实进程 | 第二进程返回 1，错误包含地址与 OS 原因；原进程继续正常响应 |
| 可配置地址真实进程 | `127.0.0.2:0` 实际分配 `127.0.0.2:35745`，健康检查通过 |
| 自动化 SIGINT 验收 | 默认/配置进程均返回 0，关闭及停止日志齐全，原地址不再响应 |
| 新 Windows 终端默认启动 | 从 `C:\Windows\Temp` 使用 README 的 `--cd /root/Project` 命令成功；另一新进程 curl 得到正确状态、类型及内容 |
| 新 Windows 终端配置启动 | README 的单次 `PERSONAL_HUB_BIND=127.0.0.1:3100` 命令成功，另一进程健康检查通过 |
| 实际终端 Ctrl+C | 上述 3000、3100 两次前台运行均通过终端发送 Ctrl+C，出现两条正常关闭日志，Windows 调用退出码均为 0 |
| 脚本语法 | `bash -n scripts/check-server.sh` 通过 |
| 清理 | 自动化临时文件由 EXIT trap 删除；前台服务均已停止 |

新 Windows 终端默认启动的实际时间为 14:10:00，Ctrl+C 正常退出为 14:10:21；配置启动为 14:10:47，Ctrl+C 正常退出为 14:11:03（UTC+08:00）。程序内日志对应 06:10–06:11 UTC。

可重复验收入口：

```powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
```

脚本自动定位项目、调用现有 dev-env.sh、依次运行质量检查与真实 HTTP 检查。只停止自己创建的 PID，退出时删除固定前缀的 /tmp 临时目录；默认端口若已被其他进程占用，报告错误并退出，不停止其他进程。构建产物保留在被忽略的 target 目录以便下次使用。

## 环境与历史记录保全

本轮系统包和全局配置变更为零。未修改网络、代理、SSH、镜像、uv、locale、systemd 或已有开发入口和环境自检脚本。受保护的 9 份配置与交接 ZIP 在实施前后按阶段 0 SHA-256 基线核对；阶段 0 报告和证据文件继续作为历史记录，不改写其中“当时尚无 Cargo 项目”等历史事实。

.gitignore 排除 target、本地环境与凭据、数据库及侧文件、备份、运行日志和原始交接包；Cargo.lock 保留。历史环境证据日志有明确例外，避免被通用日志规则排除。没有创建 .git、提交、远端仓库或推送。

WSL 启动时原有的 localhost 代理镜像提示仍会出现；现有显式网关代理可用，本地 HTTP 均显式 `--noproxy '*'`。该提示未阻塞依赖下载、构建或本地服务验收，故沿用现有设置。

## 剩余事项

当前阶段无阻塞。阶段 2 的持久化方案与迁移、阶段 3 的设备和同步、阶段 4 的备份及领域扩展均未实施。后续按具体需求推进；本阶段没有引入真实邮箱、账本、密码、凭据或其他个人数据。
