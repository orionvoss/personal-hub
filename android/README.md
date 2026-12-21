# Personal Hub Android

五个应用独立安装，使用各自的会话与 Room 数据库。唯一源码在本目录，Windows 构建副本由脚本生成。

| 模块 | 安装名称 | applicationId |
|---|---|---|
| time | Hub 日程 | dev.personalhub.time |
| finance | Hub 记账 | dev.personalhub.finance |
| material | Hub 资料 | dev.personalhub.material |
| mail | Hub 邮件 | dev.personalhub.mail |
| vault | Hub 密码库 | dev.personalhub.vault |

开发版使用协议 16、模块分页协议 3 和 Room schema 2。使用全新应用数据目录。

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

登录材料使用 Android Keystore 加密。模块快照与游标原子持久化。重登保留待核对请求，数据库世代变更时隔离旧请求。本阶段暂不重构 Android 软件，保留现有接口和模块方向。缓存可离线读取，完整离线增删改和自动同步尚未实现。见[接入合同](../docs/native-clients.md)。

功能矩阵、真实测试结果、最终 APK/hash、限制及本轮资源记录见[日程与记账](../docs/android/time-finance.md)、[资料与邮件](../docs/android/mail-material.md)、[密码库](../docs/android/vault.md)（早期阶段交付文档归档在 Git 标签 `archive/milestone-reports-2026-11`）。

最终交付前运行 package.ps1，它检查五包的 applicationId、实际版本和签名后复制到 android/artifacts/0.2.0-dev，并生成 manifest.json 与 SHA256SUMS.txt。发布商店或正式签名不在本阶段范围。
