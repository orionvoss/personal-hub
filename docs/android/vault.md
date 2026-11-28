# Android 密码库：实现与验收

本文件记录本阶段原生密码库客户端，不表示整个 Personal Hub 或所有未来密码库能力已经完成。唯一源码在仓库 `android/vault/`；应用 ID 为 `dev.personalhub.vault`，最低 API 29，当前开发版版本由模块 Gradle 配置决定。它具有自己的安装沙箱、Room 数据、Android Keystore 凭据、`vault` 客户端身份和模块游标，不读取其他 App 的本地库。

## 入口及职责

- `VaultApp.kt`：原生 Compose 页面、主密码输入、编辑器、剪贴板与生命周期入口。
- `VaultConflictView.kt`：四候选比较、逐字段明确选择、头冲突与已保存决定恢复。
- `VaultViewModel.kt`：瞬时解锁状态、加密草稿、正式写入、头版本变化与异步 epoch 门禁。明文不进入 SavedStateHandle 或 rememberSaveable。
- `VaultCrypto.kt`：固定格式 1 的验证与平台 JCA 加解密；不新增加密格式。
- `shared`：独立安装的登录、平台安全凭据存储、Room、模块同步、冻结请求与恢复门禁。

服务器 API 与安全合同继续以 [vault.md](../vault.md)、[vault-security.md](../vault-security.md)、[native-clients.md](../native-clients.md) 为准。Android 不经过网页、WebView 或 MCP。服务端仍只接收密文外壳，不接收主密码或明文条目。

## 已有能力—原生页面—验收场景

| 已有能力 | Android 页面/操作 | 必须验证的场景 |
|---|---|---|
| 初始化、独立主密码 | 锁定页双输主密码、明确初始化 | 完成空基线后初始化；重复初始化；回执未知时原请求恢复；未确认头禁止建条目 |
| 本机解锁/锁定 | 主密码输入、立即锁定 | 正确/错误主密码；离线完整密文副本；后台、重建、退出、头更新与五分钟空闲锁定 |
| 新建、编辑、删除 | 条目列表→编辑器 | 七类字段、规范 URL/标签/关联、明确提交、墓碑不复活、版本冲突 |
| 生成、显示、复制 | 编辑器密码区域 | 12–128 位生成、默认遮蔽、明确显示和复制、敏感剪贴板标记 |
| 搜索/完整标签 | 解锁列表 | 完整模块副本中搜索标题/用户名/URL/备注/标签；完整标签匹配；损坏条目不当成空值 |
| 多条密文草稿 | 编辑自动加密、只保存草稿、恢复草稿 | 两条离线草稿重启保留；只提交所选条目；保留原共同版本；无效字段不落明文 |
| 主密码重包 | 修改主密码对话框 | 再输旧密码、联网读最新头、新 salt/IV、条目不重写、其他已解锁端收到头更新即锁定 |
| 条目冲突 | 专用冲突核对页 | 四候选本机解密；保留当前；采用本地；所有不同字段明确选择；删除后新 ID/revision/IV 重建 |
| 头冲突 | 当前头重新设置主密码 | 不直接采用旧 wrap；用当前可解锁头重新包装；apply 前再次版本变化拒绝 |
| 决定中断恢复 | 继续执行已保存决定 | decision 成功/apply 未确认后重启；仅当前客户端决定可继续；原 decision_id 重试 |
| 同步/未知/世代 | 公共状态和恢复入口 | ACK 丢失、完整页事务、精确游标、冻结密文重试、会话到期原身份重登、旧世代候选保留 |

本矩阵中的“必须验证”是验收要求，不能把源码存在当成设备验收通过。实际结果应由本阶段交付报告和测试输出填写。

## 固定格式 1

主密码按 Web TextEncoder 对应的 UTF-8 字节解释，1–1024 字节，不 trim、不做 Unicode 归一化；孤立 UTF-16 surrogate 按 U+FFFD 处理。KDF 使用平台 `PBKDF2WithHmacSHA256`，固定 600000 次、随机 16 字节 salt、256 位输出。设备测试必须包含中文、emoji、组合字符和首尾空白，确认平台提供者行为，而不只测试 ASCII。

初始化生成独立随机 32 字节 DEK；AES-256-GCM 使用随机 12 字节 IV 和 128 位 tag。JCA `AES/GCM/NoPadding` 与 Web Crypto 都以密文后接 tag 编码。标准 Base64 无换行、规范 padding，解码后再编码必须完全一致。随机源是 SecureRandom。

AAD 为紧凑 UTF-8 JSON 数组，整数不得作为字符串，ID 和 salt 不能经过 URL 编码：

```text
["personal-hub-vault-wrap",1,vault_id,key_id,"PBKDF2","SHA-256",600000,salt_base64]
["personal-hub-vault-item",1,vault_id,key_id,item_id,revision_id]
```

新加密生成新 revision 和 IV；冻结请求的网络重试复用原外壳，不重新加密。头修改保留 vault_id/key_id 和 DEK，不重写条目。主密码变更不是数据密钥轮换，不能撤销已泄露的旧 DEK 或旧包装材料。

先校验严格外壳与固定参数，再进行 AEAD 认证，最后严格 UTF-8 解码和明文结构验证。明文字段长度按 TextEncoder 计数；JSON 编码按 JSON.stringify 的字符串语义保留孤立 UTF-16 代码单元为 Unicode 转义，不经 Java 默认 UTF-8 替换为问号，也不额外转义斜线而改变 64 KiB 边界。错误密码、篡改或错误 AAD 均拒绝，不能降级或用空条目替代。服务端版本和内容 revision 分离。

## 本机持久化和恢复

普通 Room 副本只保存密码库快照的密文外壳。所有本机编辑草稿保存于本模块 `vault-cipher-drafts-v1` 记录：每条只有 entity_id、原 base 密文快照、candidate 密文、编辑修订；一个草稿集合原子更新。数量上限 256 条、密文集合上限 32 MiB。后台同步、恢复草稿和重连都不自动提交业务。

编辑器在有效修改后延迟加密，也可明确选择“只保存加密草稿”。字段无效或加密未完成时明确显示尚未保存；锁定优先清理明文，不能为了保存草稿而持久化明文。明文编辑不保存在导航状态、旋转恢复 Bundle 或 Android 自动备份。普通返回提供先加密保存或关闭编辑选择。

写入由共享层持久冻结路径、方法、正文、身份、世代和请求 ID。密码库传入的请求只包含密文。未知结果保留密文草稿与冻结请求；不能修改正文后复用原请求 ID。删除、重包和初始化也走相同恢复门禁。清缓存或退出不删除密文草稿与待核对请求。

专用冲突先保存 decision，再 apply；保存不等于执行成功。决定 ID 与内嵌 command.request_id 一致；recreate 使用新 ID 与 base_version 0，其他采用当前版本。旧世代冲突禁止提交。无法解密任何候选时停止比较，保留密文。通用冲突详情里的 browser_required 是历史字段名，不禁止本原生 App 使用 `/vault/conflicts/...`。

数据库版本和迁移由共享 Room 层管理，不使用破坏性迁移。未来变更此密文草稿外壳时，应在读取前校验版本并提供保留数据的显式迁移；不能为绕过错误清空草稿。

## 生命周期与泄漏边界

应用后台、离开页面、主动锁定、注销、身份/世代变化、头快照变化及单调时钟五分钟空闲都会使 epoch 失效，清空可控密钥字节、明文列表、编辑器、冲突比较、搜索词和密码显示状态。异步 KDF/加密/解密返回后再次校验 epoch；失效结果不得恢复明文界面或解锁。草稿写入用独立 mutex 串行化，避免多条更新覆盖。

界面启用 FLAG_SECURE，阻止普通系统截图/最近任务缩略图暴露秘密。剪贴板只在明确点击后写入，API 33+ 标记为敏感；不能保证撤回系统剪贴板历史或其他进程已读取的内容。真实页面截图验收应使用自建模拟条目及受控测试手段，不应为截图永久取消正式保护。

Java/Kotlin 字符串、Compose 内部副本及 JCA 提供者内存不能保证物理擦除。清理引用与可控数组是减少暴露，不应宣称可证明的强制内存清零。源码不记录主密码、DEK、条目明文或完整密文到普通日志。

## 可复现的跨端测试

仓库向量是专门生成的模拟条目与模拟主密码，可提交，不含用户数据。生成器直接载入实际 `web/vault/crypto.js`，不是另一份复制的算法。Node 只用于开发验证，不成为服务或 App 运行依赖。

```powershell
# 仅在需要重新生成模拟向量时执行；会同时更新 JVM 与设备测试 fixture。
node android/vault/tools/web-interop.mjs --generate

# 在本项目 Windows 构建环境中运行；先依公共构建脚本设置隔离环境。
.\gradlew.bat :vault:testDebugUnitTest :vault:assembleDebugAndroidTest

# JVM 测试会写入模块 build/vault-interop/android-vault-vector.json。
node android/vault/tools/web-interop.mjs --verify-jvm <Windows构建副本>/vault/build/vault-interop/android-vault-vector.json
```

设备测试类 `dev.personalhub.vault.VaultDeviceCryptoTest` 在实际 Android 提供者上解开 Web 向量、编辑后加密、创建 Android 新库、重包，并拒绝旧密码/跨 ID 搬移。测试仅处理内嵌模拟向量，在测试设备目标 App 外部私有目录写出模拟结果：

```text
/sdcard/Android/data/dev.personalhub.vault/files/vault-device-interop.json
```

用本项目 ADB 拉取此模拟结果，再执行 `web-interop.mjs --verify-jvm <结果文件>`，由实际网页模块验证 Android 创建、Android 修改 Web 条目以及重包后的解密。该步骤必须执行，单纯 Android 自加自解不能证明双向互通。

JVM 定向测试另覆盖错误密码、IV/tag/revision/对象 ID 篡改、固定 KDF 参数、非规范 Base64、明文字段/大小限制、孤立 UTF-16 代码单元保真及生成器边界。网页向量与 Android 编辑回传都包含该 Unicode 边界，必须经过双向解密比较。设备 JCA 互通不替代真实 UI：还须在隔离 Rust 服务上操作初始化、编辑、草稿、冲突、主密码变更、前后台与重启，并抽查模拟标记未进入 Room 明文字段、请求、普通日志或备份。

## 本子任务当前证据

- 已只读核对网页加密实现、Rust 密文 HTTP/验证/专用冲突实现和正式文档。
- 已执行 Web 模拟向量生成，实际网页加密模块运行成功。
- 集成构建确认密码库 App、JVM 测试和设备 JCA 测试 APK 编译通过，3 个 JVM 定向测试通过；JVM 产生的创建/重包/编辑结果已由实际网页模块验证通过。
- API 36 真实模拟器上 `VaultDeviceCryptoTest` 通过，其 Android 输出拉回后已由实际网页模块验证创建/重包/编辑；这是 JCA 双向互通证据，仍不替代 UI。
- API 36 的 `VaultUiTest` 已实际通过真实原生登录、初始化/既有模拟库解锁、创建、编辑、密文草稿、Activity 重建锁定/恢复、主密码重包、旧密码拒绝、主动锁定及删除，全流程约 44.796 秒。另一个真实 `vault` 客户端制造同对象冲突，测试经四候选页面明确选择字段、保存专用密文决定并 apply，随后解密核对服务器结果。
- 已保存并视觉核对 6 张模拟数据页面截图（锁定、编辑、列表、重建锁定、重包后列表、密文冲突）。仅 instrumentation 临时清除 FLAG_SECURE，等待窗口焦点和渲染帧后抓取并拒绝黑图，finally 恢复保护；正式应用保护不变。API 29 和其他尚未执行的验收结果以最终集成报告为准。

最后 Unicode 编码边界更新后，4 个 JVM 密码学测试全部通过；更新向量的 API36 VaultDeviceCryptoTest 在12.834秒通过，JVM及设备输出分别由实际网页 crypto.js 验证创建、重包和编辑全部通过。
