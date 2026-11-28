# 五个原生 Android App 实施与交付

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

本阶段实现日程、记账、资料、邮件、密码库五个独立原生 Android App。每个应用可单独安装、登录及完成自己的主要业务，只有网页聚合。它们直接使用现有 Rust HTTP，不包装网页、不经过 MCP，不依赖另一个 App 的数据库。本阶段不宣称日程全部未来范围完成。

## 开工与环境

2026-11-11 从干净 main 的 948884dc537a9cb84886ac9ed8a3bd17566f321e 开始；fetch/pull --ff-only 无新增提交，任务分支 feat/native-android-apps。原仓库没有 Android 工程。核查了 AGENTS、产品/架构/开发/同步/五领域合同及只读 AccountingApp 参考。

唯一源码为仓库 android/，Windows 默认构建副本为 F:\work\PersonalHubAndroid\source。JDK、SDK、公开 Gradle 缓存、AVD、临时文件和开发签名全部放在新建独立构建根；未执行原 AccountingApp 的脚本，未修改它或 cloud-mail，也未读取其账本、凭据、签名或 AVD 数据。

固定使用 AGP 9.1.1、Gradle 9.6.0、AGP 内置 Kotlin、Compose compiler 2.2.10、Compose BOM 2026.02.01、Room 2.8.4、JDK 25.0.3、Java 17 字节码、SDK/build tools 36。最低 API 29，目标 API 36。参见 [AGP 内置 Kotlin](https://developer.android.com/build/migrate-to-built-in-kotlin) 与 [Room 数据保留迁移](https://developer.android.com/training/data-storage/room/migrating-db-versions)。Lint 的版本升级建议不构成盲目升级已核对工具链的理由。

全部脚本只设置当前 PowerShell 进程环境，不改全局代理、SSH、Git 或环境变量。Rust 仍是原来的单服务和 SQLite，没有新增生产运行时、常驻协调服务、广告或遥测 SDK。

## 实现与业务矩阵

| 应用 | 主要原生闭环 | 详细合同与矩阵 |
|---|---|---|
| Hub 日程 | 日历、待办、项目/时期、父子任务、主要归属及多关联、多个执行时段、精确完成时间、重复事件/待办及发生项、独立草稿 | [日程与记账](../android/time-finance.md) |
| Hub 记账 | 账户/币种、八位金额计算器、收支/转账、筛选与编辑、分币种汇总/月预算、余额核对、周期计划/账期明确确认、连续录入与草稿 | [日程与记账](../android/time-finance.md) |
| Hub 资料 | 笔记/书签/文件增删改查、分类标签/有限关联、SAF 文件选择/导出、按需下载/分享与离线状态 | [资料与邮件](../android/mail-material.md) |
| Hub 邮件 | 账户、系统浏览器 Graph 授权、cloud 同会话选择、完整排序分页、正文/附件、草稿/回复/转发、明确发送及外部 unknown 核对 | [资料与邮件](../android/mail-material.md) |
| Hub 密码库 | 初始化/解锁/锁定、增删改查/生成/复制、密文草稿、主密码重包、专用四候选及逐字段密文冲突 | [密码库](../android/vault.md) |

记账的加载、偏好、计划到期和草稿恢复不动账；邮件保存和恢复不发送，外部 unknown 不自动重发；重复待办预览不物化。所有正式写入遵循原版本和原请求幂等规则，明确提交后才进入服务器权威。

## 独立安装与恢复

| applicationId | 实测 Android UID | 独立私有数据库 |
|---|---:|---|
| dev.personalhub.time | 10152 | hub-time.db |
| dev.personalhub.finance | 10153 | hub-finance.db |
| dev.personalhub.material | 10154 | hub-material.db |
| dev.personalhub.mail | 10155 | hub-mail.db |
| dev.personalhub.vault | 10150 | hub-vault.db |

五包同时安装，分别有名称、图标及 MainActivity。各包固定 program:true 与本模块 scope，独立生成 client ID/恢复证明，Keystore 密钥也受各 UID 隔离；没有 all 范围、共享 UID、共享数据库或聚合安装包。普通重登复用原身份。生产只允许 HTTPS，loopback HTTP 留给隔离联调。

服务端保持 schema 22、全量协议 14、模块合同 1、备份格式 1，生产 Rust/API 未修改。共享模块只使用模块 changes/ack，按返回 next_cursor 前进，允许缺号和空页；快照/游标/ACK 标记原子落盘后确认；同一身份所有同步和业务命令串行。

请求先冻结完整原文再发出，未知结果保持原键/原身份/原世代。恢复门禁错误不能释放之前的 unknown。整库恢复后旧身份普通重登失败，旧副本/草稿/请求保留，明确重新接入才建立新身份和基线，不能自动跨世代重放。保留内容面板可只读核对，认证材料逐层过滤。具体测试与脚本见[恢复验证](../android/recovery-validation.md)。

Room schema 1 导出在 android/shared/schemas，禁止破坏性迁移。未来升级必须显式保留草稿、身份、游标、请求与归档。系统备份/设备迁移被排除，普通查询缓存清理及退出不删除草稿或未知请求；卸载、清除应用存储和丢失 Keystore 不承诺恢复未提交内容。

密码库格式 1 严格复用现有 KDF/AEAD/AAD/编码；主密码独立于访问密钥。普通库和日志不存主密码/条目明文，后台、重建、锁定与头变化清除可控明文，正式窗口启用 FLAG_SECURE。抽查模拟数据库及 WAL 的测试明文标记为 0 次匹配；这不等于可证明 JVM 内存物理擦除。

## 实际设备验收

全部设备操作使用独立 PersonalHub_API_36 / emulator-5580（API 36 x86_64），1080×2340、443 dpi，约 390dp 宽。Rust UI 夹具在 3391，邮件仅连接仓库模拟 Graph/cloud 服务；空基线/整库恢复另用全新3392临时库。未接入真实邮箱、密码、账本或公网部署。

以下是分次真实运行的成功结果，不声称从未发生调试失败或一次整套执行全部成功。早期发现的离屏语义定位、系统文件按钮、重入邮箱表单及测试前置状态问题都经修正并定向复验；原日志保留本地。

| 验收项 | 已通过的实际断言 |
|---|---|
| 日程 2 个 UI 场景 | 项目/父子任务独立完成、重复实例唯一；两段纳秒计划、明确完成/取消保留计划、定时事件与日历投影；草稿界面重建 |
| 记账 2 个 UI 场景 | 最小金额单位、跨币两端精确余额、编辑返回/重建；月预算、查询计划不入账、实际金额确认账期、不可重复确认、调整换端点重核对 |
| 资料 UI 与系统文件 | 笔记/书签创建编辑、本机草稿；真实 DocumentsUI 选择、明确上传/保存、导出 SHA-256 一致、系统分享入口及删除墓碑 |
| 邮件 UI 与系统文件 | 最新列表、明确保存和发送；模拟响应丢失产生 unknown，重建不重发；安全正文/附件导出哈希、分享及 reply_to；系统浏览器 Graph 回调往返与 cloud 一次性候选选择 |
| 密码库 UI | 初始化/创建/编辑、密文草稿、重建锁定/恢复、主密码重包/旧密码拒绝/删除；另一独立身份并发更新、四候选明确选择、重新加密及正式 apply |
| 密码学互通 | 实际 web/vault/crypto.js 创建→Android JCA 解密；Android 创建/编辑/重包→同一网页代码解密；包含中文、emoji、组合字符、首尾空白和孤立 UTF-16 surrogate |
| 共享恢复 11 场景 | 两种 ACK 丢失、SQLite 页事务失败、完整多页、未知成功回执去重、会话撤销原身份重登、跨模块/旧全量入口拒绝、清缓存/退出保留、重接入事务回滚和旧 context 拒绝 |
| 真空基线/整库恢复 2 阶段 | ACK 0 不能绕过未读基线、空页 ACK 丢失保持门禁；正式 CLI create/check/restore 换世代，旧会话撤销，旧草稿/unknown保留，2对象各1份、自动重放0次 |
| 离线及真实进程结束 | 暂时撤销3391转发后编辑本机草稿，后台/回前台/界面重建；adb force-stop 后重新启动仍可恢复，服务器未出现这笔草稿 |
| 独立安装与布局 | 五包不同UID/数据库；约390dp实际页面、键盘输入/隐藏、返回/长表单滚动；密码库正式截图保护与模拟测试截图分开 |

JVM 30 个测试覆盖精确金额、时间/DST/重复身份、邮件排序、资料规则、同步结构与保留记录脱敏、密码学边界。API 36 JCA 更新向量最后一次设备运行12.834秒，JVM与设备结果由实际网页模块分别解密通过。密码库 UI/冲突44.796秒；资料文件7.631秒、邮件阅读6.401秒、Graph/cloud授权8.753秒。其他分次计时与失败后复验见领域文档，不能把整场耗时当成单个方法耗时。

API 29 设备镜像下载多次遇到 Google 官方源 TLS 握手/连接失败，未降低TLS验证、未改变全局代理，未把这一限制隐藏为通过。已按 minSdk29 构建并完成无 NewApi 错误的 Lint，实际设备证据仅覆盖 API36。Android10实体设备/镜像验收仍是明确限制，符合本阶段允许如实记录无法执行的最低版本设备验证要求。

## 截图与本地证据

实际截图保存在 android/verification/screenshots/：日程8张、记账9张、资料8张、邮件11张、密码库6张，共42张。密码库截图仅测试期间对合成内容临时解除保护，检测非黑画面后保存，finally恢复 FLAG_SECURE；正式APK没有截图旁路。

关键画面包括 time-calendar/time-projects、finance-transfer-editor/finance-explicit-bill-confirmation、material-file-detail/material-after-process-restart、mail-native-message-detail/mail-external-unknown/mail-cloud-account-ready、vault-03-list/vault-06-ciphertext-conflict。具体文件名以本地目录为准。

本地忽略目录还保存各测试类 instrumentation 结果、generation设备/服务器证据、安装/启动及查询采样、跨端模拟向量输出和完整服务端检查日志。证据包含合成数据，不随 Git 上传；源码含可重跑测试及夹具，不包含运行库、凭据或工具链。

## 受影响路径资源样本

独立 Windows 工具目录约7.39GiB：SDK3.425、AVD2.594、Gradle公开缓存1.269、JDK0.096，其余很小；构建副本另计。开工C/F可用约102/277GiB，中途核对101.83/267.91GiB，包含本次工具/模拟器/构建状态，不归因于生产服务。

同一模拟器每包单次冷启动 am start -W 的 TotalTime：日程1447ms、记账1475ms、资料1550ms、邮件1536ms、密码库1492ms。它包含模拟器/开发版开销，不是低端实体机或统计百分位承诺。

Windows通过loopback直接访问真实Rust的一次小样本：日程132条历史/2页基线25ms，记账28条/1页8ms，资料8条/1页17ms，邮件61条/1页24ms，密码库13条/1页6ms；对应常用首查询6/3/8/8/2ms。包含请求解码及每页ACK，不包含Android Room/绘制，不是吞吐基准。设备恢复/SAF测试另外覆盖真实落盘与附件哈希。没有生产服务代码或依赖增加，1核700MB目标保持，既有资源回归随完整服务端验收检查。

## 构建、签名与交付

源码组织、初始化、构建、安装、启动和隔离服务脚本见 [android/README.md](../../android/README.md)。默认版本0.1.0-dev / versionCode1，为可安装的开发调试版，非商店正式签名包。开发密钥为本项目独立生成，随机保护口令仅在本机构建根保存；不复用原记账App签名、不提交密钥或口令。五包同一项目开发证书不改变各自UID/沙箱隔离。

package.ps1 核验每包applicationId/版本/签名后，生成本地 android/artifacts/0.1.0-dev/ 下五个APK、manifest.json和SHA256SUMS.txt。最终哈希与Git交付核验记录在下节。日程不新增本机提醒或推送；密码库不新增系统自动填充；真实外部邮箱及正式生产部署不在此次验收范围。

## 最终交付核验

最终冻结源码五个 assembleDebug / assembleDebugAndroidTest 构建成功，30个JVM测试全部通过，六个模块 Lint 为0错误；仅保留可选库升级/KTX/状态装箱建议。Windows Kotlin daemon曾遇到临时编译备份目录清理异常，Gradle自动使用后备编译完成且整体退出码0；没有清空用户缓存或跳过测试。

完整 scripts/check-server.sh 于2026-11-11通过：fmt、严格Clippy、96单元、174进程/HTTP测试及正常构建。2个浏览器常驻夹具和1个新增恢复夹具在普通cargo test中按定义忽略，本轮所用UI与恢复夹具已分别实际运行通过并输出CLEANED=1；不能将忽略夹具计作普通测试通过数。

五个最终APK均已校验applicationId、版本和签名，并再次同时安装成功。文件位于仓库本地 android/artifacts/0.1.0-dev，哈希如下。Git按任务分支验收→合并main→推送→核对远端SHA→清理已合并分支的流程交付；最终提交/远端核对结果另记本机 android/verification/delivery.json，不把APK、数据库、凭据、SDK、缓存或截图加入Git。

| 模块 | APK文件 | 字节数 | SHA-256 |
|---|---|---:|---|
| time | personal-hub-time-0.1.0-dev.apk | 29979183 | 7aa05cadf9612844a21aedd4859fc2d0ae894533e73ab40125df92f482e23521 |
| finance | personal-hub-finance-0.1.0-dev.apk | 29822179 | 7a1b1cd1f03090b0de5102df4d623c233e115bf7a12e7b245fc3d1722b68219a |
| material | personal-hub-material-0.1.0-dev.apk | 29381935 | 1af243c55a9db46d7bf7a361cedadc1a3a42abdbb9537faf51f3ac2e6d540851 |
| mail | personal-hub-mail-0.1.0-dev.apk | 29767547 | fbdf095c829e6b5472e80df353bc498f291284c4ace8992c72a2f56369200e3a |
| vault | personal-hub-vault-0.1.0-dev.apk | 29832375 | 60818152adbe51c193383a662afbb4253134b322a985959415cc414a6290f572 |
