# 阶段 4：基本备份恢复底座

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

日期：2026-10-23（Asia/Hong_Kong，UTC+08:00）。

## 交付和边界

已实现并实际验收：运行中 SQLite 的完整一致性快照、本机独立校验、恢复到新目录、由正常入口运行恢复库，以及恢复后的授权失效、同步世代和两终端基线重建。正式入口为本机管理命令，不增加备份、下载或恢复 HTTP 接口。

开始时 main 工作区干净，origin 为既有私有仓库；fetch --prune 和 pull --ff-only 后仍是交接提交 57770922868a8be199d46f128163398886a19616。在新建 feat/backup-restore 分支实施，没有初始化仓库、回退历史或覆盖后续提交。阶段 0–3 报告、环境资料和证据保留原样。

本轮只运行独立临时数据库、模拟凭据和无敏感记录，不读取、备份或替换用户实际数据库。没有实现待办、其他业务、客户端、插件运行时、远程备份、调度、加密备份或部署平台。下一步为另行实施时间领域最小待办。

## 正式入口与配置分流

~~~text
personal-hub backup create <existing-db> <new-backup-directory>
personal-hub backup check <backup-directory>
personal-hub backup restore <backup-directory> <new-restore-directory>
~~~

| 对象 | 含义 |
|---|---|
| existing-db | 已存在的本应用 schema 4 文件，允许服务正在使用；只读打开，缺失明确失败 |
| backup-directory | 固定格式的正式备份目录，只有 database.sqlite3、manifest.json 两个文件 |
| new-backup-directory | 尚不存在的新备份目录，父目录须已经存在 |
| new-restore-directory | 尚不存在的新恢复目录；完成后包含 database.sqlite3 |
| 相对路径 | 相对于管理命令的启动工作目录；支持空格和其他合法文件名 |
| 已有/链接/冲突目标 | 不覆盖、不合并目录、不跟随目标符号链接，不改变用户文件 |
| 原目录的路径别名 | 解析父目录后检查目标，再以拒绝替换的原子重命名发布；来源本身和已有别名均拒绝 |
| 恢复到备份内部 | 拒绝，保护原备份目录及其固定内容 |

主程序在服务配置解析、数据库打开和迁移之前分流 backup 子命令。因此检查、恢复、参数错误或校验失败不会打开默认 data/personal-hub.sqlite3，也不受 PERSONAL_HUB_BIND/DB_PATH 的无效设置影响。没有回退到默认数据库的行为。设备管理和无参数服务继续沿用原配置语义。

备份命令不初始化、不迁移、不修复来源；schema 3 或更早的运行库须先通过正常启动/设备管理升级。检查旧备份原件不等于正常启动，不能靠启动原件“完成校验”。

Windows/WSL 的完整备份、检查、恢复、重新登记与启动命令见 [运行指南](../operations.md#本机备份校验和恢复)。恢复实例显式设置 PERSONAL_HUB_DB_PATH=<恢复目录>/database.sqlite3，并选择新监听地址；不会自动切换或停止原实例。

## 一致性方案与依赖选择

使用现有 rusqlite 0.40.2 的 backup 功能和 SQLite Online Backup API。它从数据库连接读取逻辑页，包含 WAL 中已经提交的数据，适合运行中的文件库；不能用普通复制主文件替代。依据为 [SQLite Backup API](https://sqlite.org/backup.html) 和[接口约束](https://sqlite.org/c3ref/backup_finish.html)，并核对本地已锁定的 rusqlite backup.rs 实现。

create 的过程：

1. 用 NOFOLLOW、只读文件描述符检查来源类型，再用 SQLite READ_ONLY/NOFOLLOW 打开，绝不带 CREATE。
2. 设置 5 秒 busy_timeout，建立只读事务；首次成功读取 sqlite_schema 时固定完整已提交快照。
3. 在独立私有输出连接上初始化 Backup API，每次复制 128 页。固定的来源读事务避免并发写入使备份不断重启，也保证元信息、记录、日志和幂等结果属于同一状态。
4. 完成后释放来源事务/连接。只在私有输出上规范为 DELETE 日志模式，关闭并同步，得到无需 WAL/SHM 的独立快照。
5. 独立只读检查快照，再计算其长度/SHA-256、生成清单并完成发布准备。

快照时点是步骤 2 的成功读取，可能晚于命令开始；创建时间记录制品生成时间，不等于精确事务时间。此后提交的变更不属于该快照。来源是 DELETE 模式时，固定读事务可能让写入短暂等待；来源是 WAL 时，其他连接可继续提交。来源的 journal_mode、全局配置和行数据不改变，也不执行来源 checkpoint。SQLite 仍按正常机制使用读锁及 WAL 索引侧文件，不能把“不修改来源业务数据”解释成任何侧文件字节永远不变。

来源读锁最多等待 5 秒；分步复制设 30 秒期限，遇 Busy/Locked 在复制开始后的 5 秒期限内以 25 毫秒间隔重试，输出连接 busy_timeout 为 100 毫秒。期限在 SQLite 调用/分步之间检查，不是对损坏硬件 I/O 的强行取消。检查、摘要、复制、随机源、SQL 和锁等待均在 spawn_blocking 中。

依赖只做必要调整：

- rusqlite 启用已有 Backup API 功能。
- tempfile 3.27.0 从开发依赖提升为运行依赖，用于受保护的私有目录和作用域清理。
- 将锁文件已有的 rustix 1.1.5 声明为直接依赖，使用 Linux renameat2(RENAME_NOREPLACE) 安全发布，不写 unsafe FFI。
- 复用现有 sha2、getrandom、Serde/serde_json；没有增加压缩、归档、日期时间库或备份框架。

Cargo.lock 仅在本包依赖列表增加 rustix；所有 package/version/checksum 保留，没有下载或升级依赖、安装工具链或系统包。

## 格式版本 1 与清单

目录固定为：

~~~text
<backup-directory>/
  database.sqlite3
  manifest.json
~~~

没有清单控制的路径字段；代码只读取上述固定名称，拒绝额外文件（包括 WAL/SHM）、缺失文件、非普通文件和输入文件符号链接。输入文件非阻塞打开后再确认类型，避免特殊文件被当作快照。清单上限 16 KiB，严格 JSON 类型、重复/缺失/未知字段均拒绝。

| 清单字段 | 含义/校验 |
|---|---|
| backup_format_version | 必须为 1 |
| application | 必须为 personal-hub |
| sqlite_application_id | 必须为 0x50485542 / 1346917698 |
| schema_version | 必须为 4，与实际数据库一致 |
| backup_id | 每次创建独立随机的 64 字符小写十六进制标识 |
| created_at_utc | YYYY-MM-DDTHH:MM:SSZ，UTC；解析并规范化核对 |
| snapshot_bytes | 独立 SQLite 文件实际字节数 |
| snapshot_sha256 | 64 字符小写 SHA-256，校验实际文件内容 |
| sync_generation | 快照内的历史身份，与数据库逐项核对 |
| high_watermark | 快照内最大变更序号，与数据库逐项核对 |

application_id 和摘要只用于本地格式识别和损坏检测，不是认证、签名、加密或防止恶意伪造。本阶段只处理所有者控制的可信本地备份。备份包含 _storage_probe、设备摘要/撤销/确认、记录/版本/删除标记、全部变更、sqlite_sequence、幂等请求/结果及历史元信息；不包含明文凭据文件和机器配置。应像数据库一样保护制品本身。

当前只接受格式 1/schema 4 的完整保留历史，不接受其他应用、未知未来版本、旧 schema 备份、额外自定义表/触发器或历史已被手动裁剪的库。未来升级须明确扩展兼容性，不能悄悄解释未知结构。

## 校验与防止内容替换

check 在独立 0700 临时目录内复制固定快照，restore 则在目标父目录的私有暂存目录复制。两者读取有界清单，通过已打开的普通文件描述符复制不超过声明长度加一字节，再核对实际长度和 SHA-256。文件在读取期间缩短、增长或变化导致不匹配时失败。

校验和恢复准备共同使用这一份私有副本；不在校验后重新读取原备份数据库。原件可重复恢复，检查/恢复前后原件字节均不变。副本使用经过百分号编码的 immutable=1 只读 URI 打开，特殊路径字符不会变成 URI 参数，也不会对原件建立侧文件或迁移。

实际检查包括：

- 应用标识和 schema 版本；预期列及唯一历史行。
- 将所有嵌入迁移仅在一个独立内存库中执行，比较完整 sqlite_schema 对象定义；不迁移备份或检查副本。
- PRAGMA integrity_check(1) 和 foreign_key_check。
- ID、文本长度、设备进度上界、历史身份及恢复来源/时间。
- 记录与最终变更的内容、版本、删除状态一致；逐记录版本从 1 连续递增、对应全局序号递增，删除后没有新版本。
- 变更序号、sqlite_sequence 和保留历史连续一致。
- 每个持久幂等请求和结果可解析，成功结果与请求、设备、序号、对应变更完全一致；业务冲突引用有效保留快照。
- 每个变更恰好对应一条成功幂等结果，不能只有记录/日志或只有收据。

数据库/JSON 错误被转为不含内容的操作错误。CLI、服务日志和报告不打印记录正文、凭据摘要、明文令牌或认证头。

## 权限、发布与失败边界

暂存目录通过明确的创建权限 **0700** 创建；快照和清单独占创建为 **0600**，umask 可进一步收紧。验收发现当前 tempfile 默认目录权限受普通目录默认值影响，因此生产路径显式传入 0700，并检查实际权限。已有父目录不自动 chmod；所有者应保护其访问和写入权。最终目录继承暂存目录权限，恢复数据库同样为 0600。

目标预检拒绝已有文件、目录、链接或不明冲突。暂存目录与最终目标在同一父目录，发布前同步所有已关闭文件及目录，再同步父目录；使用 renameat2 的 NOREPLACE 语义原子重命名，目标在预检之后被其他进程创建也不会覆盖。文件系统不支持该操作时失败，没有危险替代路径。[rustix 的接口](https://docs.rs/rustix/1.1.5/rustix/fs/fn.renameat_with.html) 与本地编译/竞争测试均核对通过。

| 阶段/情况 | 实际状态 |
|---|---|
| 参数、来源、目标或前置检查失败 | 来源/已有目标不变，无成功制品；不打开默认库 |
| 复制、校验、准备或重命名前失败 | 目标不存在；作用域清理本次私有暂存目录，原件和运行实例不变 |
| 目标竞争导致发布失败 | 竞争者目标内容不变；本次暂存被清理 |
| SIGKILL/进程崩溃发生在发布前 | 可残留 0700 .personal-hub-pending-*；没有最终目标，check 明确拒绝暂存目录，即使其文件已完整 |
| 原子重命名成功 | 最终目标完整出现，暂存对象不再拥有最终目录 |
| 重命名后父目录同步失败 | 返回明确“complete artifact published but parent sync failed”错误；完整目标可能存在，不能据错误自动覆盖重试 |
| 重命名后、成功退出前中断 | 调用者可能不确定结果；先核对明确目标，使用新目标重试 |
| 成功退出 0 | 所有准备、原子发布和父目录同步已成功返回 |

恢复目录没有备份清单，不能作为 backup check 的备份输入；它的数据库可用正常服务器入口打开。发布后结果不确定时先检查目标和数据库身份，或选择另一个新目标重新正式恢复，不删除/覆盖已有目标。中断残留仅在确认没有相关操作运行、核对绝对路径及归属后手工清理。

这些 fsync/重命名边界提高正常文件系统的持久化与可见性保证。本轮实际验证进程、SQLite 事务、I/O 错误和中断，没有验证断电、磁盘固件、硬件损坏或所有文件系统行为。

## 恢复安全事务和历史身份

追加 migrations/0004_sync_history.sql，原迁移 1、2、3 原样保留：

- 新增 singleton=1 的 sync_history：generation、restored_from_generation、restored_from_backup、restored_at_utc、baseline_sequence。
- 给 devices 增加 baseline_required 和 baseline_seen_cursor。
- 新库/首次 v3 升级生成一次随机历史身份；正常重启不重新生成，旧库已有设备、确认和数据不重置。
- 沿用统一迁移事务、未知版本拒绝、失败整体回滚和完成后不重跑。真实进程验证包含 v3 全状态升级及在迁移 4 中途 ALTER 冲突后的回滚。

正式 restore 通过所有备份校验后，在**已验证的私有副本**内执行一个 BEGIN IMMEDIATE 事务：

1. getrandom 生成全新 256 位历史身份，记录直接来源世代、backup_id 和 UTC 恢复时间。
2. baseline_sequence 固定为备份 high_watermark；记录、版本、删除标记、变更序号/内容及幂等历史不改动。
3. 全部原设备 revoked=1、acknowledged_cursor=0、baseline_required=1、baseline_seen_cursor=-1。
4. 提交并关闭，重新检查恢复库的完整性及历史状态，文件同步后发布。

原设备 ID/摘要作为历史保留，不删除后重用，也没有重新启用入口；新设备必须由所有者以新 ID 单独登记。即使某设备仅在备份之后被撤销，旧快照中的有效摘要也因全量撤销而不能重新访问。恢复不生成或打印令牌。对于备份之后才出现、因而不在旧快照里的设备，其旧凭据同样无法匹配恢复库；本阶段没有超越快照的全局设备名注册中心。

同一备份恢复两次得到独立随机世代；每次后续正式恢复都会再次撤销该快照中的所有设备。正常重启保留世代及重新登记的授权。原幂等历史只是历史证据，原设备被撤销且 ID 不可重用，无法用旧凭据读取缓存。

备份之后尚未纳入快照的变更无法凭空恢复。旧快照中可能保留后来已删除的记录，这是明确选择较早恢复时点的结果；旧终端凭旧历史静默覆盖/复活记录则由下述协议拒绝，不能混为一谈。

## 同步协议兼容变化和基线

/devices/me 增加 sync_generation、baseline_required，仍返回 device_id 和 acknowledged_cursor。它只需凭据，用于明确发现当前历史；所有 /sync/* 请求必须携带唯一的 X-Personal-Hub-Generation，值为 64 字符小写十六进制。push/ack JSON 与 changes 的 after/limit 形状保持不变，现有版本/幂等/删除规则继续使用。

处理顺序在同一认证事务中为：凭据与撤销 → 世代头 → 解析请求 → 基线/游标/版本 → 幂等缓存/操作 → 提交。服务器不会根据游标数值或 base_version 猜测历史，不提供自动切换/重放旧队列。

| 情况 | 响应 |
|---|---|
| 缺失/错误/已撤销凭据，包含旧缓存重试 | 401 unauthorized，优先于世代错误 |
| 有效凭据但缺少世代头（旧客户端） | 400 sync_generation_required |
| 世代头重复或格式错误 | 400 invalid_sync_generation |
| 世代不同，即使数值在范围内 | 409 sync_generation_mismatch |
| 基线未建立时 push、跳页或确认未投递进度 | 409 baseline_required |
| 正常同世代业务请求 | 原有成功、version_conflict、record_deleted、idempotency_key_reused、cursor_regression 等语义 |
| GET /health | 原协议精确保持，不增加字段 |

世代/基线拒绝不写幂等结果；缓存命中也不能绕过认证和世代校验。新增模拟终端会通过 /devices/me 首次发现并固定世代，不在请求失败时自动刷新既有世代。

恢复实例中每个新登记设备默认需重建基线，确认从 0 开始。基线期间：

- 拉取 after 必须等于本设备已确认游标，最初为 0；不能拿数值合法的旧位置跳页。
- 拉取成功只更新已投递上界 baseline_seen_cursor，不推进确认；丢失响应可重拉同一未确认页。
- 确认不允许超过已投递位置；应用并可靠保存页面之后再确认 next_cursor。
- 确认达到恢复时固定的 baseline_sequence 才解除写入限制；空历史也要拉空页、确认 0。
- 此后仍应拉完 has_more 的剩余页，并按原同步协议持续增量同步。服务端确认是终端声明，无法证明终端的真实本地磁盘状态。

新本地基线、设备身份、世代必须配套，旧终端队列不能仅换成新世代头再重发。完整客户端与离线存储尚未实现；本轮是两个独立模拟终端在 HTTP 上重建基线及继续同步的可执行验收。

## 实际验收和证据

完整入口：

~~~powershell
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
~~~

~~~bash
/root/Project/scripts/check-server.sh
~~~

本次从 Windows 新 PowerShell 进程、C:\Windows\Temp 工作目录执行，通过绝对路径进入同一 WSL 项目。完整验收于 **2026-10-23 20:27:52 UTC+08:00**（脚本 12:27:52Z）开始，退出 0；本地 logs/phase4-acceptance.log 被忽略，不上传。

| 验证 | 实际结果 |
|---|---|
| cargo fmt --check | 通过 |
| cargo clippy --all-targets --locked -- -D warnings | 全部目标通过，无警告 |
| cargo test --locked | 29 单元 + 15 真实进程/HTTP 集成，共 44 passed，0 failed/ignored |
| cargo build --locked | 构建后实际启动通过 |
| 完整快照 | 验收表、设备/撤销/确认、记录/版本、删除标记、日志、序号和成功/冲突幂等历史全部核对 |
| WAL 在线备份 | 实际 30 次 HTTP 写入与备份命令重叠，快照含 7 条完整变更及收据；每条收据/内容/版本与其变更一致 |
| 未检查点 WAL | 独立读事务保留 WAL；在备份前提交的 WAL-only 记录进入快照，而测试中的普通主文件副本没有该行 |
| 服务和日志模式 | 备份前后 HTTP 可用，来源仍为 WAL；没有为备份修改来源日志模式 |
| 清单/文件拒绝 | 合法通过；缺文件、截断、重算摘要后的损坏内容、错误/无效摘要、无效/重复/未知清单字段、未知格式、其他应用、旧/未来 schema、缺表/额外触发器、外键和序号异常均拒绝 |
| 跨表一致性拒绝 | 重算正确摘要后，单独篡改记录、变更、请求、结果、缺失/重复收据或未来确认进度仍拒绝；备份原件字节保持不变 |
| 路径和权限 | 0700/0600 实测；空格、百分号、问号、井号和 Unicode 路径可恢复；冲突文件/目录/链接、来源/别名及内部路径拒绝 |
| 校验/恢复分流 | 无效环境、无效参数、缺失/损坏备份不创建默认 data；检查原件无变化 |
| 正式恢复 | 同一备份恢复两次，历史数据逐表与备份时点一致，各自世代不同；备份后新增记录不在恢复库 |
| 授权安全 | 所有旧凭据 401，包括备份后才撤销的设备和旧缓存重试；旧 ID 重登失败，新凭据仅由 owner add 发放 |
| 世代安全 | 新凭据携带旧世代的 after=3/cursor=3（当前高水位 5）均明确 409；base_version=2 与恢复记录碰巧匹配仍拒绝 |
| 两个新终端 | A/B 取得新世代，分别从 0 分页拉取并确认，形成相同基线；基线前写入/跳页/盲确认被拒绝 |
| 新世代业务 | 新建、修改、版本冲突、同键重试和删除传播通过；旧删除 ID 不复活；缓存重试也受世代校验 |
| 真正新进程 | 恢复服务 PID 27183 → 27477；世代、凭据、幂等成功/冲突和确认游标 8 均保留 |
| 恢复库再备份 | 在新世代继续修改后再创建并校验备份，历史收据与恢复后数据仍通过完整检查 |
| 真实 I/O 失败 | 子进程忽略 SIGXFSZ 并设置 RLIMIT_FSIZE=8 KiB，SQLite 复制/恢复文件复制中产生 EFBIG；来源/已有目标不变，无最终输出或暂存残留 |
| 真实数据库锁失败 | 其他连接 BEGIN EXCLUSIVE 后，备份约 5 秒明确失败；释放锁后来源字节/全表一致、HTTP 继续正常 |
| 真实进程中断 | 暂存已创建后 SIGKILL；最终目标不存在，留下 0700 暂存且检查拒绝；原库字节不变 |
| 发布竞争 | 在预检后创建含用户文件的目标目录，NOREPLACE 拒绝发布，已有文件不变，本次暂存清理 |
| 原阶段回归 | v1/v2/v3 升级、重复启动、未知/损坏库拒绝、迁移/写入失败整体回滚、认证/撤销、版本/删除/幂等/分页、健康精确协议、路径/监听及 SIGINT 均通过 |

安全证据摘录（不含记录正文、令牌或摘要）：

~~~text
test result: ok. 29 passed; 0 failed; 0 ignored
PASS live WAL backup: 30 overlapping HTTP writes; 7 complete changes/receipts; uncheckpointed row included; source journal mode retained
PASS restore: backup high=5; unique histories for two restores; old credentials/cursors/requests rejected; two baselines rebuilt; new create/update/conflict/retry/delete retained across PID 27183 -> 27477
PASS failure atomicity: real EFBIG during snapshot/copy and 5-second exclusive-lock timeout; sources unchanged; no final or pending outputs; existing target retained
test result: ok. 15 passed; 0 failed; 0 ignored
server-check=passed; test services stopped; temporary databases/side files removed on exit
~~~

7 项阶段 4 真实进程测试也可单独运行：

~~~bash
cd /root/Project
./scripts/dev-env.sh cargo test --locked --test device_sync backup_restore -- --nocapture
~~~

所有测试有自己的临时目录，含凭据的目录显式 0700，凭据文件 0600；本地 curl 均显式 --noproxy '*'。服务守卫/EXIT trap 只停止自己创建的 PID；TempDir 清理数据库、备份、恢复库、侧文件、请求/响应、凭据以及中断残留。真实故障由操作系统文件大小限制、数据库独占锁和进程信号制造；主服务没有故障注入或隐藏测试模式。

## 文件和后续

| 文件 | 职责 |
|---|---|
| src/backup.rs | 显式命令、快照、私有复制、校验分流、恢复安全事务和原子发布 |
| src/backup/validation.rs | 只读格式、schema、完整性、外键和同步/幂等一致性 |
| src/backup/tests.rs | 制品损坏、兼容性、路径/权限、跨表异常及发布竞争 |
| migrations/0004_sync_history.sql | 稳定世代、恢复来源及基线字段 |
| src/auth.rs / src/sync.rs / src/http.rs | 同事务鉴权、强制世代检查和基线门禁 |
| tests/device_sync/backup_restore.rs | 运行中备份、恢复、同步安全、真实失败/中断和跨进程验收 |
| scripts/check-server.sh | 纳入全部新增测试并更新 schema 4 回归 |
| README / 路线图 / 架构 / 忽略规则 | 当前操作、范围和制品隔离 |

系统包、工具链、全局 Git、SSH、代理和其他系统配置变更为零；没有访问或修改 AccountingApp、cloud-mail。上传仅限源码、迁移、锁文件、脚本和正式文档；数据库、备份/清单、凭据、日志、构建、原 ZIP 和环境历史资料均不上传。

本阶段没有未完成或未通过的必要验收。已知边界是本机可信完整备份、当前格式/schema、固定保留历史、手动指定新恢复目录和重新授权；不自动找回备份后的变更，不做跨机器/多实例合并、增量/加密/云备份、断电/硬件证明、完整客户端或历史清理。下一步按后续授权进入时间领域最小待办。
