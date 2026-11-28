# 五个 Android App 的服务端接入边界

2026-11-11 用户明确：**日程、记账、资料、邮件、密码库分别对应五个 Android App，本地数据各自独立，只有网页聚合展示。** 服务端继续一个 Rust 主服务及 SQLite；自行托管邮箱另由 Mox 保存原件和投递队列，Hub 保存同步副本与明确操作，不复制五套业务后端。当前 schema 23、全量同步协议 15、模块同步合同 2。旧模块合同的交付事实见[模块客户端同步交付](history/33-module-client-sync.md)，本轮演进见[邮件下一阶段](history/35-mail-next-stage.md)。

## 已有业务入口

原生 App 直接调用 JSON／二进制 HTTP API，不加载网页、不使用 DOM，也不通过 MCP 转接。网页和 MCP 只是同一服务的客户端；通用恢复与认证代码不能成为浏览器专有能力。

| App | 正式入口与规则 | 完整合同 |
|---|---|---|
| 日程 | `/todos`、`/events`、`/event-series`、`/projects`、`/todo-series`、`/calendar/resolve-time`；完成、计划、截止、关系和重复发生项使用原正式命令，`/calendar` 只是网页入口 | [项目与子任务](time-projects.md)、[执行时段](time-execution.md)、[重复待办](time-recurring-todos.md) |
| 记账 | `/finance` 下的账户、流水、汇总、账期和 `/finance/commands`；金额使用精确十进制字符串，不能先转浮点；转账两端同事务 | [记账](finance.md) |
| 资料 | `/materials/entries`、`/materials/commands` 与 `/materials/blobs`；文件内容与元数据分开，元数据必须明确保存 | [资料](material.md) |
| 邮件 | `/mail` 下的账户、授权、消息、内容、Hub 草稿、操作队列；排队、执行和 unknown 核对边界保持 | [邮件](mail.md) |
| 密码库 | `/vault` 的密文头、条目和专用冲突接口；格式 1 的 KDF、AEAD、AAD、编码及随机数规则必须跨端一致 | [密码库](vault.md)、[密码学合同](vault-security.md) |

偏好、快捷新增、“再记一笔”、焦点和键盘操作由各 App 在本机实现。它们只能准备可核对的编辑状态，不能绕过服务端正式命令、自动入账或自动发信；服务端不增加网页专用的快捷写入通道。

列表的完整性由各接口的真实分页合同决定：记账流水沿用 `at_sequence`，变化后收到 `finance_refresh_required`；邮件消息传回不透明 `next_after`，变化后收到 `mail_list_changed`，须重读。资料／密码库的 ID seek 页没有冻结快照参数，组成完整集合时必须比较各页 `sequence`，变化则重读或改用同步副本；不能把当前页重排冒充完整排序，也不能用短页推断结束。二进制 BLOB 按需经认证读取，不放进普通同步流。

原生 JSON 解码须将版本与游标保存为精确整数、金额保存为规范十进制字符串；UTC 时间保留原 RFC3339 纳秒精度，不先经浮点数或毫秒时间戳再回写。日程计划／截止／完成以及记账业务日期仍是不同字段，不能因 Android 控件只提供一个时间值而合并。

跨模块关联只保存已有 `{kind,id}`，通过 `/references` 按需取摘要。单个 App 可在自己的界面呈现链接或摘要，无须安装其他 App 才能保存本模块对象；它不能直接修改其他领域权威，也不复制第二份账本。密码库秘密不能进入这些明文摘要。

## 独立登录、版本与未知结果

每个 App 的每次安装拥有独立的客户端身份、恢复证明、游标和未确认请求。本机偏好及业务缓存也分别保存，不能五个 App 共用一个可竞争的请求槽。

1. `POST /auth/login` 使用 `program:true`、`access_key`、本 App 固定的 `sync_scope` 和 `X-Personal-Hub-Login: 1`。范围只取 `time/finance/material/mail/vault`；省略范围的旧端仍是 `all`，网页与 MCP 保持全量上下文。生产 HTTPS 登录的 Host／Origin 必须与配置的服务入口一致；不为原生 App 放宽 CORS 或网页 CSRF。
2. 服务返回 `session_token` 与 `client:{id,secret}`。后续用 `Authorization: Bearer …`，不混用网页 Cookie、CSRF 或网页 client-proof 请求头。程序会话绝对 90 天、闲置 30 天；客户端使用平台安全存储保存会话和恢复证明，避免写入日志、URL和普通备份。
3. 普通重登带回原 `client` 和同一 `sync_scope`，保留本地游标和原请求；令牌到期不等于新设备。同身份更换范围会被拒绝。读取 `/devices/me` 获取世代、游标、基线门禁及同步协议；模块身份另返回 `sync_scope` 和 `module_sync_protocol:2`。业务请求携带 `X-Personal-Hub-Sync-Protocol: 15` 与 `X-Personal-Hub-Generation: <返回的世代>`，不自行生成或猜测世代。
4. 写入前持久保存实体 ID、`request_id`、原版本、世代、路径和完整请求正文。成功以完整有效回执为准；断网、超时、取消、500 或缺失回执都是尚待核对，原身份、原键和原正文重试，不能新建请求碰碰运气。
5. 同一对象竞争保存候选，由用户明确决定；不自动合并同对象不同字段。密码库使用 `/vault/conflicts/...` 专用密文接口；普通详情中的历史字段名 `browser_required` 表示须有本地解密与专用通道能力，并非原生程序被禁止使用该专用 API。
6. 整库恢复是运维行为，会更换世代并撤销所有旧端；各 App 保留原草稿及未知请求供核对，不能在新世代自动重放旧请求。密码库主密码与站点访问密钥独立。

模块身份首次接入及备份恢复后的新接入均须完成本模块基线，期间允许读取，正式命令、上传及邮件授权保持锁定；不能仅凭读取了一个列表绕过门禁。旧 `all` 身份的规则不变：普通未恢复库不额外强制初始基线，恢复库仍要求全量基线。

邮件授权接受 Cookie 与程序 Bearer 会话。Graph/Gmail 的 `oauth/start` 返回 `authorization_url`；原生 App 传 `{"return_to":"android_mail"}` 并用系统浏览器打开。服务器回调消费一次性 state，重新检查会话／客户端／世代／账户版本后，只能跳转固定的 `dev.personalhub.mail://oauth/complete?authorization=complete|failed`；网页默认仍回到 `/mail?authorization=...`。App 收到回跳后通过原 Bearer 会话读取账户状态，不信任 URI 自报成功。URI 不含令牌、密码、state 或用户邮箱，客户端不能指定任意回调 URL。Hosted 开户使用持久冻结的 `request_id/base_version/address`；已有账户授权凭据仅作临时输入。cloud-mail 的选择票据保持原会话绑定，MCP 不读取邮箱凭据。配置与失效恢复见[OAuth说明](mail-oauth.md)和[自建邮箱](selfhost-mail.md)。

上述范围是已认证所有者为单个安装实例选择的复制与操作边界：领域读写、历史及冲突受范围限制，越界返回 `409 sync_scope_mismatch`；`/search` 也只返回本域。只有显式 `/references` 保留跨模块有限摘要读取。持有所有者访问密钥的人仍可另外建立其他范围或全量身份，因此这不是多用户权限或第三方委托系统。

## 模块同步合同 2

模块身份使用以下接口，另加 `X-Personal-Hub-Module-Sync-Protocol: 2`。合同 2 要求理解 Gmail/Hosted、可选线程和实际来源 Bcc、SMTP 投递阶段；合同 1 和全量协议 14 端明确要求升级，不忽略新对象后 ACK。路径范围须与身份一致，`all` 不使用这些接口；模块身份不能调用 `/sync/changes`、`/sync/ack` 或历史通用 `/sync/push`。

| 接口 | 请求与结果 |
|---|---|
| `GET /sync/modules/{scope}/changes?after=N&limit=100` | `after` 必须等本身份已确认游标；`limit` 为 1–200。返回完整 `changes`、`next_cursor`、`has_more`、`high_watermark`，并标识模块合同与范围。 |
| `POST /sync/modules/{scope}/ack` | 正文 `{"cursor":N}`。只接受服务端投递的 `next_cursor` 或已确认游标的幂等重试；任意猜测、中间序号或超前确认均拒绝。 |

| 错误 | 客户端处理 |
|---|---|
| `409 sync_scope_mismatch` | 登录恢复范围、请求路径或目标领域与身份不匹配；修正调用，不自动换身份重放业务。 |
| `409 module_sync_required` | 模块身份误用全量同步入口；改用模块接口，不能把全量页存入本地模块库。 |
| `409 module_sync_protocol_upgrade_required` | 模块合同头缺失、重复或不支持；停止猜测并检查客户端版本。 |
| `409 module_sync_cursor_mismatch` | 拉取起点或 ACK 非当前允许位置；读 `/devices/me`，结合本机已落盘页核对，不能跳到最大水位。 |
| `409 baseline_required` | 先完成本模块初始／恢复基线；读取列表不代表同步已经完成。 |

缺失／不匹配的世代、失效会话和旧协议继续使用既有固定错误。初始确认位置为 0；尚未读取空基线时重试 ACK 0 不会解锁写入，仍须读取并确认服务器返回的空页。

日程范围包括 `todo/event/series/project/todo_series`；记账、资料、邮件、密码库分别只包含自身类型，仍保留该类型内全部 kind 与历史。模块页允许全局序号缺号，客户端必须按本模块对象版本验证，不要求相邻全局序号差 1。读到本次水位末尾时 `next_cursor` 会越过其他模块的序号，空页也可能推进；不能根据最后一条对象序号或页长自行计算游标。每页目标 1 MiB，完整合法大对象可独占超目标一页，不截断正文或历史。

服务器每个身份只保留一个未确认页的边界。未确认时重复拉取返回相同的 `changes` 和 `next_cursor`，即使改变 `limit` 或有新数据也不会覆盖原区间；正常增量中的 `high_watermark/has_more` 可以反映随后到达的数据。客户端先原子保存整页、本模块派生状态和游标，再确认。ACK 丢失时先读 `/devices/me`，若已经确认则继续；否则按原位置补确认。相同 App 的多个执行单元须串行使用该安装身份，不能争抢游标或未确认请求。

初始基线在注册时固定目标水位，分页期间的新写入不会不断抬高目标；读完并确认该目标后才解锁写入，之后再拉新增量。客户端在宣告基线完整前，还须核对本模块内部关联（例如任务关系、账户交易、密码库头与条目）；不得用半页数据覆盖本地未提交草稿。跨模块引用仍由服务器校验，App 只保存已有引用 ID 和按需显示的摘要。

冲突列表先按身份范围过滤再分页，详情、历史、保存决定及应用也检查同一范围；密码库继续走专用密文通道。未知写入的冻结请求、精确金额、邮件外部 unknown、明确动账和显式发送合同保持。

迁移 22 的固定范围、基线目标和模块索引保持，迁移 23 显式扩展邮件规则 3、Gmail OAuth 状态和加密开户声明；旧身份、请求、回执和对象字节不重编码。备份格式 1 支持 schema 4–23，旧备份按原版本严格校验，再升级私有副本。整库恢复继续撤销所有旧端并换世代，各 App 保留原草稿／未知请求，明确重新接入后只重建自己的模块基线。历史消息缺少 `thread_id/bcc` 时仍以原 JSON 验证，不能补空字段破坏历史回执。

## 客户端交付时的合同验证

五个 App 分别用隔离身份验证登录恢复、完整分页、本域正式写入、未知请求原样重试、版本冲突及换世代；密码库另外用相同测试向量验证 Web 与 Android 双向加解密，邮件另外验证系统浏览器授权及明确发送。只建立共享协议实现所需的有限代码，不要求五个 App 共享 UI、聚合安装包、常驻守护进程或数据库。五个 Kotlin/Compose 原生应用源码在 [android/](../android/README.md)，模块矩阵、构建与实际设备验收状态见[Android 阶段记录](history/34-android-implementation.md)。未修改 AccountingApp 或 cloud-mail，未接入真实数据。
