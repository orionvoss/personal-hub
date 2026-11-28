# Android 资料与邮件客户端

本文件记录两个独立原生客户端的实现与验收映射。服务端权威合同分别为 [material.md](../material.md)、[mail.md](../mail.md) 和 [native-clients.md](../native-clients.md)。Android 源码唯一来源是仓库 `android/`；构建环境、签名、五应用隔离和模块同步见 Android 总体文档。

- 资料：模块 `:material`，包及 applicationId `dev.personalhub.material`，入口 `MaterialApp`。
- 邮件：模块 `:mail`，包及 applicationId `dev.personalhub.mail`，入口 `MailApp`。
- 两者为 Kotlin / Compose / Material 3 原生界面，领域 ViewModel 管理状态，调用共享 `HubRepository` 的正式 HTTP、独立 Room 草稿与模块副本。无 WebView、MCP 转接或另一个 App 的私有库依赖。
- 当前构建定义为最低 API 29、目标 API 36、`0.1.0-dev` 开发版；最终 APK 信息以交付清单的文件和 SHA-256 为准。

## 资料能力与验收映射

| 已有服务端能力 | Android 页面与实现 | 主要验收场景 |
|---|---|---|
| note / bookmark / file 条目 | 原生列表、详情、按类型编辑器；标题和正文优先，分类/标签/关联按需展开 | 三类创建、读取、编辑、删除；Unicode、空文件与边界长度 |
| 完整查询与筛选 | 完整模块同步副本上的 ID BINARY 排序、搜索、类型/分类/标签筛选；每次显示 25 项 | 超过 25 项完整查询，墓碑排除，尚未完整基线明确提示 |
| 共同基准与幂等命令 | create / replace / delete 只走 `/materials/commands`；保存原快照和精确 Long 版本 | 冲突保留候选；共同旧值和服务器当前值可比较，使用共享“连接与恢复”标准 decision/apply |
| 本机草稿 | 输入即写独立 Room 草稿；保存到本机/保存到服务器分别显示 | 界面重建、返回、恢复草稿；仅本机保存不产生服务端条目 |
| 文件内容与元数据分离 | SAF 选择文件，最多 32 MiB，内部私有文件暂存；明确上传后再明确保存元数据 | 选择后离线保留；上传回执哈希/字节数一致；未上传文件不能伪装服务器条目 |
| 下载与分享 | BLOB 按需下载、SHA-256/长度校验；SAF 导出、FileProvider 临时读权限分享 | 已下载离线副本；未下载文件明确失败；长中文文件名；不申请全盘存储权限 |
| 跨模块关联 | 仅保存 `{kind,id}`，详情明确按需读取 `/references` 摘要 | 目标缺失不删除引用；不复制其他模块权威数据 |

资料列表没有把普通 API 列表的第一页视为完整基线。展示集合来自已经原子落盘的完整模块流；基线尚未确认时显示“结果尚不完整”，写入仍受共享门禁控制。搜索覆盖标题、正文/备注、分类、标签、URL 和文件名，不扫描文件内容。

文件暂存在 `filesDir/material-staging`，尚未提交时不会随普通缓存清理删除。确认元数据已保存，或用户明确丢弃草稿后，删除该草稿持有的暂存字节。按需下载副本放 `cacheDir/shared/<sha256>/`，可由系统回收；文件元数据仍保留，离线时是否可用以实际校验后的字节为准。旧服务器文件历史不由客户端清理。

## 邮件能力与验收映射

| 已有服务端能力 | Android 页面与实现 | 主要验收场景 |
|---|---|---|
| 多来源账户 | 邮箱卡片、配置、标签/启用状态 | 只选择服务器允许的来源，已绑定来源身份不更换邮箱 |
| Graph 程序授权 | 原生 Bearer 调用 oauth/start，系统浏览器打开返回地址；回前台同步核对 | App Bearer 不进入 URL；固定服务器 callback；授权后账户状态核对 |
| cloud-mail 程序授权 | 临时密码输入、候选邮箱选择；一次性票据只留当前会话内存 | 密码提交后及后台时清空；票据不跨会话恢复；重复消费由服务端拒绝 |
| 完整消息查询 | 邮箱/文件夹、未读、Hub 归档、搜索；正式消息不透明游标续页 | 30 封以上跨页，短页不等于结束；409 mail_list_changed 保留现有列表并要求刷新 |
| 最新优先与离线查询 | 按账号识别本人发件；纳秒/偏移/闰秒精确键，缺时间置后、同时间 ID BINARY；香港时间显示 | 离线结果固定集合；断网续页重新从本机副本开始，不混用服务器游标 |
| 正文与来源副本 | 原生纯文本展示；HTML 提取文本并移除活动元素，不自动加载图像；完整性与来源缺失提示 | 只接受当前选择且版本一致的正文；原 HTML / MIME / 来源 JSON 按明确操作导出 |
| 附件 | SAF 多选、每封最多 10 个、单个最多 2 MiB；按需下载/导出/分享入站附件 | 本机待上传与服务端已保存区分，长度/哈希校验，转发省略附件明确提示 |
| Hub 草稿、回复、回复全部、转发 | 原生撰写页、本机自动草稿、Hub 保存、来源草稿保存 | 未编辑结构化地址和逗号标签原值保留；回复使用 reply_to；cloud 能力差异显式禁用 |
| 明确发送 | 用户确认当前来源/地址/主题/附件后，保存 Hub 草稿→冻结 queue→明确 execute | 普通保存/恢复/同步不创建 send；同草稿版本已存在 send 时先进入操作核对 |
| 外部操作状态 | 操作列表显示 queued / in_flight / accepted / confirmed / unknown / failed / conflict / cancelled | queued 明确执行/取消；unknown 不自动发送；只同步来源核对；mark_sent/mark_not_sent 只记录结果 |
| 明确重试与远端冲突 | unknown/failed send 的专用“再次发送（可能重复）”；冲突另建独立草稿 | retry_of 与冻结版本/内容保持；unknown 明确重复风险确认；conflict 的另建只打开编辑器 |
| 已读、移动、删除 | 邮件详情的明确来源操作确认 | cloud 不支持标未读/移动；Graph delete 为移入已删除；均走正式操作队列 |
| Hub 整理、关联 | 标签/归档/关联表单，单独本机保存与服务器保存；按需摘要 | 整理草稿保存原快照版本，重建不覆盖当前编辑；不改变原邮箱目录 |

邮件正文缓存由共享层限制为最近 20 封、总计 8 MiB，并要求客户端上下文与当前模块快照版本匹配。离线搜索覆盖摘要及版本匹配的已下载正文；未缓存内容需要联网。附件、原始 MIME、来源 JSON 不进入普通同步流。大正文逐段显示，用户可继续显示剩余内容，服务器原件不被截断。

邮件发件附件暂存在 `filesDir/mail-staging`；上传后仍保留本机来源追踪，Hub 草稿明确保存成功或用户明确丢弃后释放暂存。下载副本放 `cacheDir/shared/<sha256>/`，文件名按 UTF-8 长度限制且不会控制路径。

## 恢复与身份边界

所有实体 ID、请求 ID、原版本、HTTP 方法、路径、正文、身份和世代由共享层冻结并持久保存后才发出业务请求。网络未知结果停留“尚待核对”，不换键重试。确定 409 版本冲突交由共享标准冲突接口，领域编辑器不会通过直接改 base_version 绕过冲突决定。

两领域编辑模型同时保存 `context_id`；保存草稿和命令传入原上下文，由共享 mutex 内核对。上下文变化清空内存详情/编辑界面，旧草稿仍在原上下文保留，不能跨世代自动提交。普通重登沿用原安装身份。输入草稿不是服务器成功回执，文件上传也不是资料条目/邮件草稿保存。

邮件 HTTP 请求的未知回执与外部发送状态 `unknown` 分开处理。前者由共享层原样核对冻结请求；后者只能由用户在操作页核对或明确重试。应用启动、界面恢复和普通同步都不会执行 queued 或重新发送 unknown。

## 验证入口与记录

领域单元测试：

```powershell
.\gradlew.bat :material:testDebugUnitTest :mail:testDebugUnitTest
```

- `MaterialModelTest`：UTF-8 字节边界、含凭据书签拒绝、空文件与上传门禁、路径文件名拒绝、超 JavaScript 安全整数的版本恢复、完整副本过滤。
- `MailModelTest`：完整集合最新排序、纳秒/偏移/闰秒、缺时间回退、未编辑结构化地址与标签保留、待上传附件门禁、回复全部地址去重。

真实 UI instrumentation：

- `MaterialUiTest.noteBookmarkAndLocalDraftThroughNativeUi`：真实登录，笔记创建/编辑，Activity recreate，书签，本机草稿不提交/恢复/丢弃。
- `MailUiTest.fullPaginationDraftAndExplicitMockSendThroughNativeUi`：真实登录、30 封消息分页、Hub 保存不建发送、编辑与 recreate、确认发送、冻结地址检查。
- 测试运行时必须传入隔离 `hubOrigin` 与 `hubAccessKey`，不硬编码凭据。邮件额外传 `hubMailUnknown=true` 时，测试要求测试提供方已安排下一次发送响应丢失，并验证 unknown 在 recreate 后不重发。
- 页面截图写入各测试 App 的 `getExternalFilesDir(null)/screenshots/`，由总体设备脚本取回；两应用不能共享私有存储或安装身份。

本文件只标识实现与验收映射，不把“已有测试源码”表述为已经通过。实际构建、单元、设备结果及截图路径由本阶段总体验收记录登记。SAF 系统选择器/分享、Graph 系统浏览器往返、cloud 同会话选择、最低 API、离线切换、进程终止和故障注入仍需以设备运行证据逐项确认。所有邮箱验证仅使用仓库模拟服务与隔离数据，不连接真实邮箱、不发送真实邮件。

### 补充设备场景

- `MaterialFileUiTest.fileUploadDownloadShareAndDeleteThroughSystemUi` 使用 MediaStore 准备唯一隔离文件，真实 DocumentsUI 选择，UI 明确上传与保存，再使用真实 DocumentsUI 导出；通过设备 SHA-256 核对导出字节，打开系统分享选择器并验证条目删除墓碑。未 stub Intent，不自动向任何应用或联系人发送文件。
- `MailReadingUiTest.nativeBodyAttachmentDownloadAndShare` 查询 fixture 的 `Graph g1`，原生读取 HTML 提取后的安全正文，实际导出 `source.bin` 并核对哈希，打开系统分享选择器，再验证回复编辑器采用 reply_to；不会发送邮件。
- 设备测试拒绝非 loopback origin；发件测试在 UI 选择 `preview-outlook` 对应的“工作邮箱（模拟）”，并断言来源地址为 `outlook@example.test`。实际运行结果仍以总体验收记录为准。
- 列表、详情和各编辑页使用独立的可恢复滚动状态；进入新条目的编辑器从首部开始，返回已有列表恢复该列表的位置。离线地址搜索包括 from、to、cc 和 reply_to。

- `MailAuthorizationUiTest.graphSystemBrowserCallbackAndCloudSameSessionChoice` 在原生页面新建独立模拟连接，Graph 使用设备安装的系统浏览器完成既有服务器 callback，返回 App 后核对 ready；cloud 使用模拟登录信息获取两个一次性候选，在同一程序会话选择第一邮箱并核对来源身份。测试不发送邮件，并检查普通草稿/请求日志未保存模拟登录密码。
- Graph 模拟授权的动态端口来自隔离 `GET /mail/config` 的 `cloud_origins[0]`；仓库模拟 peer 将同一 origin 用于 Graph 授权和 cloud API。设备除反向主服务端口外还需反向该动态端口。它属于隔离测试环境，不更改生产回调或产品网络合同。
- 原生文件上传也携带编辑时的 `expectedContext`，由共享锁内验证，防止暂存文件读取期间重新接入后上传到新的上下文。

邮件首屏将文件夹、未读与归档放入可收起的“更多筛选”，已启用筛选即使收起仍有摘要提示。操作与账户错误显示中文核对建议；执行中显示中文进度，不把内部 phase 或错误代码当作日常提示。原始错误与阶段仍保留在服务器回执，状态和请求合同没有变化。

邮箱设置的每次打开有独立编辑会话；新建邮箱不会恢复上一次新建名称或来源，Activity 重建保留当前会话的输入与编辑原版本。授权设备测试连续新建 Graph/cloud 连接，先断言空白新表单，再验证填写后的 recreate；账户创建失败会输出包含 notice 的语义树、模拟账户安全摘要及截图，不以加长超时掩盖失败。

## 本轮实际设备结果

资料基础笔记/书签/本机草稿场景通过；MaterialFileUiTest在7.631秒通过真实SAF选择/上传/元数据保存、导出哈希、分享入口及删除。OfflineLifecycleTest分别在5.091秒和3.248秒通过断网编辑、真实前后台/重建和adb force-stop后的草稿恢复，未自动提交。

MailReadingUiTest在6.401秒通过真实正文/附件导出及reply_to；MailAuthorizationUiTest在8.753秒通过Graph系统浏览器回调、返回原生页核对、cloud同会话候选选择，并验证再次新建不继承旧名称、当前表单重建保留输入。此前显式发送接受及模拟发送响应丢失unknown两种场景分别通过，unknown重建不重发。所有邮件均为本机模拟提供方，无真实发件。

最后6个MailModelTest与4个MaterialModelTest全部通过。早期SAF错误选中页脚容器、外部UI返回等待、按键注入与新邮箱表单状态复用问题已定位修复并定向复验，未通过清空应用数据掩盖。最终截图资料8张、邮件11张，保存在本地忽略的android/verification/screenshots对应模块。
