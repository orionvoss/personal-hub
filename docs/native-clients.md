# 五个 Android App 的服务端接入边界

适用服务器 schema 27，协议 16，模块分页协议 3，Room schema 2。

**日程、记账、资料、邮件、密码库分别对应五个 Android App，本地数据各自独立，只有网页聚合展示。** 服务端保持一个 Rust 主服务和 SQLite。Mox 接收入站邮件并保存原件，Hub 从回环 IMAP 拉取副本。旧 APK 对应的阶段验证记录归档在 Git 标签 `archive/milestone-reports-2026-11`。

## 已有业务入口

原生 App 直接调用 JSON／二进制 HTTP API，不加载网页、不使用 DOM，也不通过 MCP 转接。网页和 MCP 只是同一服务的客户端；通用恢复与认证代码不能成为浏览器专有能力。

| App | 正式入口与规则 | 完整合同 |
|---|---|---|
| 日程 | `/todos`、`/events`、`/event-series`、`/projects`、`/todo-series`、`/calendar/resolve-time`；完成、计划、截止、关系和重复发生项使用原正式命令，`/calendar` 只是网页入口 | [项目与子任务](time.md#项目时期与子任务)、[执行时段](time.md#执行时段与完成时间)、[重复待办](time.md#重复待办与网页提醒) |
| 记账 | `/finance` 下的账户、流水、汇总、账期和 `/finance/commands`；金额使用精确十进制字符串，不能先转浮点；转账两端同事务 | [记账](finance.md) |
| 资料 | `/materials/entries`、`/materials/commands` 与 `/materials/blobs`；文件内容与元数据分开，元数据必须明确保存 | [资料](material.md) |
| 邮件 | `/mail` 下的账户、授权、消息、正文、附件和 Hub 本地整理，收信通过账户同步入口显式触发 | [邮件](mail.md) |
| 密码库 | `/vault` 的密文头、条目和专用冲突接口；格式 1 的 KDF、AEAD、AAD、编码及随机数规则必须跨端一致 | [密码库与密码学合同](vault.md#安全算法与威胁边界) |

偏好、快捷新增、“再记一笔”、焦点和键盘操作由各 App 在本机实现。它们只能准备可核对的编辑状态，不能绕过服务端正式命令、自动入账或自动发信；服务端不增加网页专用的快捷写入通道。

列表的完整性由各接口的真实分页合同决定：记账流水沿用 `at_sequence`，变化后收到 `finance_refresh_required`；邮件消息传回不透明 `next_after`，变化后收到 `mail_list_changed`，须重读。资料／密码库的 ID seek 页没有冻结快照参数，组成完整集合时必须比较各页 `sequence`，变化则重读或改用同步副本；不能把当前页重排冒充完整排序，也不能用短页推断结束。二进制 BLOB 按需经认证读取，不放进普通同步流。

原生 JSON 解码须将版本与游标保存为精确整数、金额保存为规范十进制字符串；UTC 时间保留原 RFC3339 纳秒精度，不先经浮点数或毫秒时间戳再回写。日程计划／截止／完成以及记账业务日期仍是不同字段，不能因 Android 控件只提供一个时间值而合并。

跨模块关联只保存已有 `{kind,id}`，通过 `/references` 按需取摘要。单个 App 可在自己的界面呈现链接或摘要，无须安装其他 App 才能保存本模块对象；它不能直接修改其他领域权威，也不复制第二份账本。密码库秘密不能进入这些明文摘要。

## 登录与分页

应用使用 Hub 密钥派生登录凭据，按[会话合同](26-owner-access-sync-design.md)请求独立程序会话。凭据由 Android Keystore 保护。每个应用只拉取自己的模块，不下载其他模块的正文。

通过 `GET /devices/me` 获取数据库世代和协议。业务请求携带 `X-Personal-Hub-Generation` 与 `X-Personal-Hub-Sync-Protocol: 16`。使用 `GET /sync/modules/{scope}/changes?after=0&limit=100` 分页，带 `X-Personal-Hub-Module-Sync-Protocol: 3`。模块序号可跳跃，按返回的 `next_cursor` 前进。快照和游标必须在同一 Room 事务中落盘。断网或事务失败后重读相同页。没有服务端 ACK。数据库恢复后不能自动向新世代重放旧请求。

## 尚未交付的离线写入

保存时应直接在 Room 事务中更新正式记录及待同步标记，保留请求 ID、原服务端版本和必要的删除标记。进程重启或网络恢复后自动按依赖顺序提交。不同对象独立合并，同一对象真实冲突保留本地修改并提示核对。重复删除应安全收敛，不根据客户端时间选胜者。拉取不可覆盖待同步记录，只有对应页面和本地待处理状态都落盘后才能推进进度。当前尚未实现这套自动流程。
