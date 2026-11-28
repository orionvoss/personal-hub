# Android 模块同步与恢复验证

这里是隔离开发验证，不是部署步骤。生产服务没有新增恢复 HTTP 接口、故障开关或协调服务。所有数据库、访问密钥和条目均由临时测试夹具创建；不打开 3000 预览、真实账本或真实邮箱。

## 同一世代故障恢复

设备测试类 `dev.personalhub.shared.RecoveryIntegrationTest` 使用真实 Rust HTTP、真实 Room 与 Android Keystore。每个测试用 ContextWrapper 指向新建私有目录，模拟独立安装实例；不清空五个 App 或参考记账 App 的沙箱。实际同时安装五个 App 的隔离性仍须另外验收。

临时故障代理只绑定 Android 设备的 127.0.0.1，转发至 ADB reverse 对应的隔离 Rust 服务，并省略认证正文。故障场景包括：

1. ACK 已被 Rust 接收，但成功响应截断；重建 Repository 后补确认原边界。
2. ACK 未到达 Rust；本机完整页已落盘，重建后仍确认原边界。
3. SQLite BEFORE INSERT 触发器拒绝快照写入；整个页、游标和 ACK 标记回滚，网络上没有 ACK。
4. 正式写入已在 Rust 成功，但响应 JSON 截断；重启、会话撤销及原身份重登后，冻结正文和原请求键原样重试，仍得到首次 sequence/version。
5. HTTP 200 的不完整有效 JSON `{}` 不被当作业务成功。
6. 跨模块读取及旧全量同步端点拒绝，不改身份或游标。
7. 清查询缓存、退出和重登保留未知请求与草稿。
8. 明确重新接入后，旧 context 的晚到草稿及提交在网络写入之前拒绝，旧内容保留供核对。
9. 重接入 Room 事务失败时，内存和持久身份、游标、快照、未知请求、草稿均保持；重试复用已冻结 enrollment。
10. 103 条真实 API 模拟记录保证基线跨越 100 条同步页，核对完整对象集与最终 ACK。
11. 已经成功但回执未知的原写入，在重试时收到六种合成的协议/世代/上下文/基线门禁响应，仍保留原 unknown。该项门禁是代理注入，实际整库换世代由下节独立验证。

截至本轮记录，以上 11 项已经在 API 36 模拟器执行通过，耗时约 4.643 秒。随后加入的固定端口复用仅用于下节跨进程两阶段夹具，具体重跑结果以交付日志为准。测试保留自己的私有文件供诊断；它们不进入 Git。

## 真正空基线与正式 CLI 整库恢复

独立 `3392` 服务由 `scripts/android-recovery-fixture.sh` 启动。Rust ignored 测试 `tests/android_recovery_fixture.rs` 创建全新 TempDir 和 owner；启动时断言全局 sync_changes 为零。它不配置邮件 peer，不接触正在使用的 `3391` UI 夹具。

该夹具只观察自己控制目录里的 `restore` 和 `stop` 文件；没有额外 HTTP 控制端点或常驻协调服务。收到一次 `restore` 后：

1. 校验并停止自己启动的 Rust 子进程。
2. 运行正式 `backup create`、`backup check`、`backup restore` CLI。
3. 从新的恢复目录启动同端口服务。
4. 核对世代已变化、旧客户端和会话已撤销，写出仅含非秘密世代证据的 `restored.json`。

夹具停止时释放自身进程及临时数据库/备份目录。目标始终是自己创建的新路径，不替换任何既有数据库。

先在 WSL 的仓库运行（保持该命令活跃）：

```bash
scripts/android-recovery-fixture.sh
```

输出给出 `ANDROID_RECOVERY_URL`、仅供此次夹具使用的 `ANDROID_RECOVERY_MOCK_KEY` 和 `ANDROID_RECOVERY_CONTROL`。将模拟 key 保存到构建根的私有文件，勿提交。默认 URL 为 `http://127.0.0.1:3392`；控制目录形如 `/tmp/personal-hub-android-recovery.ABC123xy`。

在 Windows 通过唯一源码的构建脚本构建测试 APK，再运行两阶段脚本：

```powershell
.\android\scripts\build.ps1 -Tasks @(':shared:assembleDebugAndroidTest')
.\android\scripts\verify-generation.ps1 `
  -FixtureKeyFile 'F:\work\PersonalHubAndroid\.tools\recovery-mock-key.txt' `
  -FixtureControlPath '/tmp/personal-hub-android-recovery.ABC123xy' `
  -StopFixture
```

脚本只接受专属 `PersonalHub_API_36`（或显式指定的 `PersonalHub_API_29`）模拟器，并建立 3392 的 ADB reverse。每次自动生成新的 hubFixtureId；已有该 ID 的测试数据库拒绝覆盖。

第一阶段 `GenerationRecoveryTest#prepareEmptyBaselineAndUnknownRequest` 验证：未读取基线前 ACK 0 仍不能写入；真实空页的 next_cursor/high_watermark 为 0；空页已落盘而 ACK 丢失时 App 写入门禁仍关闭；重试空页 ACK 后才允许明确写入。随后建立一条已确认记录、一份本机草稿和一条实际上成功但回执未知的冻结请求。

脚本触发上述正式 CLI 恢复并等到 `restored.json`，再启动第二次 instrumentation。设备端短期代理在两次执行中复用固定 loopback 端口 34992，因此 Repository 保存的服务器地址保持一致，不能把地址变化误当作世代恢复。

第二阶段 `GenerationRecoveryTest#restoredGenerationRequiresExplicitNewIdentity` 验证：旧会话失效；用原安装身份普通重登被拒绝但旧草稿/unknown 保留；只有明确重新接入才建立新身份、新世代和完整基线；恢复库中原未知操作仍只有一个 version 1 对象；旧请求不自动跨世代重放；旧 context 的晚到结果被拒绝；完成新基线后新的明确操作可以成功。

输出保存到 `android/verification/`（忽略、不提交）：

- `shared-generation-before-device.txt`
- `shared-generation-after-device.txt`
- `shared-generation-server.json`
- `shared-generation-device.json`

Rust 新夹具编译通过；`scripts/check-android-recovery-fixture.sh` 已实际通过空库启动、正式 CLI 备份/校验/恢复、新世代及自有进程重启/停止检查。API 36 两次真实 instrumentation 也已通过：空基线及 unknown 准备约 0.464 秒，恢复后验证约 0.396 秒。服务器与设备证据的旧/新 generation 一致；恢复出 2 个对象，旧草稿和 unknown 均保留，automatic_replays 为 0，新完整基线已确认。夹具最后输出 CLEANED=1，未影响 3391 服务。主机检查与实际设备证据分别保留，不互相替代。

## 本机保留内容核对

共享 `RetentionPanel` 提供全部本机草稿、冻结原请求、服务器回执及历史副本的只读字段查看，并标注旧身份/旧世代。长字符串和数组分页展开，查看不触发提交、重放或导出。密码库仅显示持久密文，不输入主密码或解密。所有层级的 credentials/enrollment 和认证密钥字段均不显示；单元测试验证该过滤不会改写原记录。
