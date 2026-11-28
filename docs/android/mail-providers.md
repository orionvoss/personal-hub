# Android 邮件来源与自建邮箱阶段

本阶段在原生 `dev.personalhub.mail` 中接入 Gmail、Outlook 和自建域名邮箱；原有 cloud-mail 连接继续保留。cloud-mail 只代表既有来源管理，不能替代自建邮箱服务。服务端与实际部署边界仍由 [邮件合同](../mail.md) 维护；早期 Android 五应用阶段交付记录（归档于 Git 标签 `archive/milestone-reports-2026-11`）仅反映此前阶段事实。

## 客户端合同

- 五个 App 一并升级为 `0.2.0-dev / versionCode 2`，固定全量协议 15、模块合同 2。仍使用独立 `program:true` 和固定模块 scope，不获取其他模块正文。
- 邮件 OAuth 使用系统浏览器和服务器固定回调；`oauth/start` 传 `return_to:"android_mail"`。服务器消费一次性 state 后只返回固定 `dev.personalhub.mail://oauth/complete`。链接不传 Bearer、OAuth code 或 token，App 仅据此重新读取认证后的账户状态，不从链接判定授权成功。
- Gmail 与 Outlook 可重新授权或通过正式幂等 `disconnect_account` 移除 Hub 持有的授权。断开保留邮件、草稿与未知发送；提供方侧的应用许可可在对应安全设置中撤销。
- 自建连接使用 `provider/config_id = hosted`。只呈现服务器允许的域名；创建地址经 `/hosted/provision` 持久冻结 `request_id/base_version/address` 后提交，未知回执仍核对原请求。已有地址在建立持久声明前拒绝，可更换未占用地址再提交新请求。服务器产生内部访问身份，密码不返回 App；由 Hub 创建的身份可留空密码重新连接。其他既有邮箱的临时密码只留当前前台输入，后台和提交后清空，不写入草稿或请求历史。
- Gmail 来源标签与 Hub 本地整理分别展示。Gmail 邮件可同时属于多个标签；用户标签操作添加指定标签并保留其他标签，`ALL_MAIL` 归档只移除 `INBOX`，`TRASH` 使用 Gmail 垃圾箱，恢复到 `INBOX` 会移出垃圾箱。只读系统标签不会出现在可操作目标中。线程入口显示同账户、已同步的同一线程邮件，不把当前副本冒充提供方最新完整线程。
- 邮件详情只展示来源实际提供的 Bcc，不推断他人的隐藏收件人；回复全部不会复制 Bcc。由 Hub 发出的邮件另可在冻结操作中核对 To/Cc/Bcc。回复本人已发送的邮件使用原收件人，不会误发给本人。
- 自建邮箱草稿由 Hub 保存。发送操作被 Mox 接管后，SMTP 的暂时失败由原持久队列继续重试；客户端不会因页面、同步、恢复或重启重新执行 send。排队、延迟重试、全部下一跳 SMTP 接受、永久失败及证据暂缺分别展示，已发送副本不当作最终送达证明。
- 自建邮件的失败或未知状态不提供原样批量重发。用户可明确另建一份清空 To/Cc/Bcc 的本机草稿，再根据退信核对需要重新投递的地址；原操作及冻结内容继续保留。部分收件人可能已接收。

Room 继续使用 schema 1；没有 destructive migration，也没有删除数据库、清空应用数据或替换开发签名。现有原子整页落盘后 ACK、旧世代保留、普通重登复用身份及请求冻结合同保持。所有源码仍在仓库 `android/`，`F:\work\PersonalHubAndroid\source` 只是单向生成的构建副本；本机实际既有独立工具与签名目录为 `F:\work\PersonalHubAndroid\.tools`。

发现不匹配的全量/模块协议时，客户端立即并持久关闭写入门禁；重启不会恢复旧缓存中的 `baselineReady=true`。本机副本、身份、草稿和原 unknown 请求保留，只有兼容协议完成同步后才重新开放提交。一次写入已经取得有效回执、但后续同步发现协议不匹配时，同样关闭门禁。

## 可复现验证

仅使用隔离 loopback Rust 夹具、模拟 Google/Microsoft 提供方和隔离 Mox；所有邮箱地址为测试域名。设备只使用 `PersonalHub_API_36 / emulator-5580`，不操作已有真实体验库或第三方收件人。

```powershell
.\android\scripts\build.ps1 -Tasks @('assembleDebug','assembleDebugAndroidTest','testDebugUnitTest','lintDebug')
.\android\scripts\install.ps1
.\android\scripts\verify-device.ps1 -Module mail -Class dev.personalhub.mail.MailThreeProvidersUiTest -FixtureKeyFile '<本机夹具密钥文件>'
.\android\scripts\verify-device.ps1 -Module mail -Class dev.personalhub.mail.MailAuthorizationUiTest -FixtureKeyFile '<本机夹具密钥文件>'
.\android\scripts\verify-mail-lifecycle.ps1 -FixtureKeyFile '<本机夹具密钥文件>'
.\android\scripts\verify-device.ps1 -Module mail -Origin 'http://127.0.0.1:3393' -Reattach -Class dev.personalhub.mail.MailHostedAccountUiTest -FixtureKeyFile '<本机夹具密钥文件>'
.\android\scripts\verify-device.ps1 -Module mail -Origin 'http://127.0.0.1:3393' -MailAccountId '<本轮隔离自建账户ID>' -Class 'dev.personalhub.mail.MailThreeProvidersUiTest#hostedDailyWorkflow' -FixtureKeyFile '<本机夹具密钥文件>'
```

首次从上一轮临时服务切换至新的隔离库时，明确通过“保留旧内容并重新接入”建立新身份；`MailThreeProvidersUiTest` 可用 `-Reattach` 执行该明确测试步骤。普通生产重登仍保留原身份。测试不能清空旧草稿或 unknown 来绕过恢复门禁。

新增设备场景包括三来源阅读、实际 SAF 附件导出 SHA-256、系统分享入口、回复全部、转发附件、Cc/Bcc、Graph/Gmail 远端草稿、明确发送及重建不重发。`MailAuthorizationUiTest` 包含 Gmail 的系统授权回 App、断开后内容保留和重新授权。`verify-mail-lifecycle.ps1` 撤销且恢复指定服务端口的 ADB reverse，跨真实前后台、Activity 重建及 `adb force-stop` 检查本机草稿与零自动发送。模拟发送响应截断后可运行 `MailUnknownRecoveryUiTest`，确认真实进程结束后仍是原 unknown、原冻结内容和唯一发送操作。

本文件列出的测试入口不等同于已经通过。实际执行结果、截图、APK 摘要及未验证项应以本阶段交付证据为准；真实 Google/Microsoft 授权、外部真实收发、最低 API 29 实机及生产部署不得由隔离设备结果代替。

## 本阶段已执行的恢复与构建检查

五个 App 使用原签名从 code 1 覆盖安装到 code 2。安装前后各自 `hub-<scope>.db` 与 WAL 的 SHA-256 全部一致（5/5），没有清应用数据；证据在本地忽略的 `android/verification/mail-stage-preupgrade.json` 和 `mail-stage-postupgrade.json`。

完整五包和设备测试 APK 构建成功，36 项 JVM 测试通过、六模块 Lint 0 错误。新增检查包括固定授权回链、Gmail 真实标签目的地、回复本人已发邮件、旧模块合同拒绝，以及不完整邮箱/草稿回执不能释放冻结请求。共享 `MailSnapshotRules` 同时用于模块页与写回执，旧的可选线程/Bcc 缺失仍可读取。

协议 15/模块合同 2 的独立 3392 临时库已完成真实 API 36 设备验证：共享恢复 11 场景通过（4.19 秒），空基线与正式 CLI 备份/校验/恢复的两个跨进程阶段均通过，恢复后阶段 0.576 秒。原 unknown 与草稿保持，恢复后 `automatic_replays=0`；这些结果只证明恢复合同，不代替三类邮箱业务和 OAuth 的设备验证。

其余四个 App 的真实 UI 回归也已完成：日程项目/子任务/重复、多个纳秒执行时段/完成取消/日历投影两个场景；记账两个场景（42.665 秒）；资料笔记/书签/草稿（9.537 秒）；密码库加解密编辑、重包及并发冲突（48.576 秒）。日程多时段场景首次因旧测试对离屏但存在的控件直接点击而失败，修正测试先滚动定位后，定向复验 15.753 秒通过；没有改动日程业务或清空测试数据。

3392 的退出保护曾因活跃期间后续 Rust 构建替换可执行文件而报身份核验失败，未记为 `CLEANED=1`。后续独立检查确认 3392 无监听且恢复夹具进程已结束，无需额外终止其他服务。相关原始日志保留在本地 `target/mail-next-android/recovery-fixture.log`。

3391 的隔离 Graph/Gmail 设备日常闭环两项最终 31.09 秒通过，包括真实附件导出哈希与分享入口、回复全部草稿、转发附件、Cc/Bcc、来源草稿和明确发送，并核对冻结主题、正文和附件。OAuth 两场景最终 15.185 秒通过：Graph 系统浏览器回 App、重建与 cloud 一次性选择，以及 Gmail 回 App、断开内容保留、重新授权。首次发现回链不需要替换 Activity 原启动 Intent；改为只读回链事件后复验通过，固定地址和认证状态核对保持。

模拟 Graph 单次发送响应截断场景 10.052 秒通过；随后实际 `force-stop` 重启核对 4.093 秒通过，仍只有原操作、原冻结内容和 `unknown`，没有新发送。邮件草稿生命周期三个独立阶段最后分别 5.39/4.897/4.459 秒通过；除撤销 ADB reverse 外，还断言对当前服务 `/mail/config` 的实际请求连接失败，覆盖后台往返、界面重建与进程结束。恢复后服务器没有这份本机草稿，自动提交/发送为零。

3393 运行真实隔离 Mox 的原生开户场景 9.907 秒通过：先遇到既有地址 409，核对版本不变且没有未确认写入；同一连接换未占用地址后创建成功；界面重建保留输入，并以服务器保管身份留空密码重新连接。实际 SMTP 注入的来信/附件经 IMAP 同步至 App。原生日常闭环最终 15.978 秒通过，覆盖正文、附件实际字节 SHA-256 和分享、回复全部草稿、带附件及 Cc/Bcc 转发、明确发送、来源同步、冻结内容不变和重建零重发。最终依据是 `confirmed/smtp_delivered`，即所有收件人下一跳 SMTP 已接受；受控 DNS 仅将测试域导向隔离接收端，没有真实外发。

该日常场景首次在来源同步过程中仅等到 Sent 副本就过早断言投递完成，测试失败原文保留在 `android/verification/mail-stage-hosted-daily-ui.log`。改为同时等待实际队列观察结果后通过；没有把 Sent 副本升级为成功证据。最终截图 `mail-hosted-created-native.png`、`mail-hosted-forward-editor.png`、`mail-hosted-next-hop-confirmed.png` 位于本地 `android/verification/screenshots/mail/`，已目视核对约 390dp 布局；附件导出只留专用模拟器 Downloads，没有写入 Windows Downloads。

最后一次共享门禁修复后，五包及测试 APK、36 项 JVM、六模块 Lint 全部重新通过（构建 58 秒），五包原签名覆盖安装成功。共享设备恢复 12 项重新通过（6.547 秒），新增场景将 `/devices/me` 全量协议、模块协议及模块页分别降至旧版，证明门禁跨 Room 重开保持关闭，unknown/草稿/安装身份保留，拒绝发送任何重放，兼容基线完成后才可核对原请求。日志为 `mail-stage-protocol-final-build.log`、`mail-stage-protocol-recovery-device.log`。

最终跨客户端审查还补强了网页共享请求恢复：原 unknown 重试遇协议、世代、基线或接入门禁时保留原 pending；代理返回非 JSON 的 4xx 同样不能宣布原操作失败。只有包含匹配错误码的结构化确定拒绝才释放请求位置，例如已占用地址 409。定向离线状态检查覆盖六种恢复门禁、400/409/422 非 JSON 回执、完整回执最终确认和地址占用正控制；该修复不改变 Android 包或冻结请求格式。

## APK 交付

五个 APK 均为 `0.2.0-dev / versionCode 2` 的开发调试包，minSdk 29、targetSdk 36；实际包元数据和原开发证书逐项核对通过。邮件包 `applicationId=dev.personalhub.mail`，大小 29,920,707 字节：

```text
\\wsl$\Project\root\Project\android\artifacts\0.2.0-dev\personal-hub-mail-0.2.0-dev.apk
SHA-256 b09bcd1ec2e69cf284c5ad3cb0343b3446b7630726cc1e7c35ab0c2c35855e80
```

其余四包及 `manifest.json`、`SHA256SUMS.txt` 位于同一目录；验证记录为本地 `android/verification/mail-stage-final-artifact-check.json`。这些构建产物、截图和原始日志均被 Git 忽略，不随源码提交。真实 Gmail/Outlook 本人授权、真实外部收发、生产部署/迁移及最低 API 29 实机验证仍待完成，不能用本阶段隔离结果替代。
