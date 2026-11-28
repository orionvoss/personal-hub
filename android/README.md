# Personal Hub Android

五个原生 App 的唯一源码是本目录；Windows 目录 F:\work\PersonalHubAndroid\source 仅为脚本生成的构建副本，不能在其中修改源码。五个应用各有独立应用 ID、沙箱、Room、Keystore、会话、同步身份、偏好、草稿和冻结请求。

| 模块 | 安装名称 | applicationId |
|---|---|---|
| time | Hub 日程 | dev.personalhub.time |
| finance | Hub 记账 | dev.personalhub.finance |
| material | Hub 资料 | dev.personalhub.material |
| mail | Hub 邮件 | dev.personalhub.mail |
| vault | Hub 密码库 | dev.personalhub.vault |

当前为 0.2.0-dev / versionCode 2 开发版，minSdk 29、targetSdk 36。五包随全量同步协议 15、模块合同 2 一并兼容升级，使用原开发签名覆盖安装；Room 仍为 schema 1，不重建数据库。开发 APK 可直接安装；开发密钥不用于商店发布。邮件接入 Gmail、Outlook 和自建域名邮箱的客户端合同见[本阶段说明](../docs/android/mail-providers.md)。

## 构建与设备

从仓库根目录的 Windows PowerShell 执行。工具版本固定在 Gradle 文件；初始化只复制参考工程的公开工具和依赖，不执行其脚本、不读取用户数据或原签名。

~~~powershell
.\android\scripts\bootstrap.ps1
.\android\scripts\build.ps1
.\android\scripts\emulator.ps1
.\android\scripts\install.ps1
.\android\scripts\launch.ps1 -Module time
~~~

脚本只在本进程设置环境变量。默认独立构建根为 F:\work\PersonalHubAndroid，所有脚本接受 -BuildRoot；如果换路径须一致。bootstrap.ps1 -ReferenceTools 可指定只含已核对 JDK、Android SDK、公开 Gradle 分发与依赖的目录。已有独立工具无需重复复制。Windows Gradle 在构建副本执行，SDK/缓存/临时文件/AVD 都在本次构建根 .tools 下。

build.ps1 单向复制源码，按已生成清单移除构建副本中不再存在的旧源码；不会反向同步或删除原仓库。第一次构建生成本项目独立的开发签名与随机保护口令；两者仅存在构建根 .tools/android-user，不进入源码或日志。密钥、私有配置、构建产物、日志、截图与 APK 均不纳入 Git；不要把参考工程签名复制过来。

独立 AVD 名 PersonalHub_API_36，序列号 emulator-5580。安装脚本先核对名字，设置约 390dp 宽手机并只安装 dev.personalhub.*，不清数据库、不覆盖原记账 App。可用已授权测试设备替换，但应另写明确的序列号操作，不能默认操作所有设备。

## 隔离联调

在 WSL 启动原有模拟服务，不使用真实库或邮箱：

~~~powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh env PHUB_UI_PORT=3391 /root/Project/scripts/ui-browser-fixture.sh
~~~

保持该进程运行。将输出的模拟访问密钥存入本机临时文件，App 地址填 http://127.0.0.1:3391 。安装脚本建立 ADB reverse；真实服务必须用 HTTPS，明文仅允许 loopback。

~~~powershell
.\android\scripts\build.ps1 -Tasks 'assembleDebugAndroidTest','testDebugUnitTest'
.\android\scripts\verify-device.ps1 -Module material -Class dev.personalhub.material.MaterialUiTest -FixtureKeyFile '<模拟密钥文件>'
~~~

测试仅操作合成内容。Graph 授权还须对 /mail/config 返回的模拟 cloud_origins 端口做同端口 ADB reverse；系统浏览器使用同一模拟提供方与固定 Rust 回调。邮件 unknown 测试通过夹具停止文件同目录的 drop-next-send 信号只截断下一次模拟发送响应；必须看到夹具 UI_BROWSER_DROP_NEXT_SEND_ARMED=1 后再运行 MailUiTest -MailUnknown，不能用于真实账户。

验证脚本保存每个测试类的结果与实际截图至 android/verification/；构建本身不能替代设备结果。密码库测试仅为合成页面截图暂时解除 FLAG_SECURE，正式应用始终启用保护。双向密码学脚本直接调用实际 web/vault/crypto.js，见[密码库接入](../docs/android/vault.md)。

## 存储与恢复

本地 Room schema 1 导出在 shared/schemas。禁止 destructive migration；未来数据库升级必须提供保留草稿、身份、请求及游标的显式迁移。自动系统备份与设备迁移被排除，重装会成为新的独立安装，不能承诺卸载后恢复未提交草稿。

凭据只以 Android Keystore AES-GCM 密文保存。完整模块页和返回游标在同一事务落盘后才 ACK；空页也确认；每个安装的同步和命令串行化。HTTP 业务请求先持久冻结完整原文，收到完整有效回执才释放。断网、无效回执及恢复门禁均保留原请求，需用户明确核对。

普通重登保持身份。整库恢复后明确“恢复后重新接入”，旧副本、草稿和未确认请求归档，只读查看且不自动跨世代重放。退出和普通查询缓存清理保留这些内容。附件缓存可由 Android 回收，尚未保存的本机文件暂存独立保留。密码库仅持久化密文草稿，后台、锁定或界面重建清除可控明文状态。

功能矩阵、真实测试结果、最终 APK/hash、限制及本轮资源记录见[本阶段交付文档](../docs/history/34-android-implementation.md)、[日程与记账](../docs/android/time-finance.md)、[资料与邮件](../docs/android/mail-material.md)、[密码库](../docs/android/vault.md)。

最终交付前运行 package.ps1，它检查五包的 applicationId、实际版本和签名后复制到 android/artifacts/0.2.0-dev，并生成 manifest.json 与 SHA256SUMS.txt。发布商店或正式签名不在本阶段范围。

离线生命周期专项可运行 verify-lifecycle.ps1 -FixtureKeyFile <模拟密钥文件>，要求此前已登录的资料测试安装且无当前草稿；脚本只暂时撤销3391转发、恢复转发并强停本轮资料App，验证后台/界面重建/进程重启。真实空基线及 CLI 整库换世代专项见[恢复验证](../docs/android/recovery-validation.md)，与3391模拟邮箱使用不同临时库和端口。
