# 密码库：网页使用、接口与安全边界

密码库入口为 `/vault`。登录凭据和密码库材料在客户端分开派生。条目和加密头各有独立版本，密文格式为 1。

## 网页操作

1. 输入 Hub 访问密钥登录。首次使用时，联网点击「创建密码库」，等服务器确认后再写入条目。已有密码库默认在联网验证登录和设备后自动解锁。升级前仅有 Cookie、浏览器清除存储或无法保存本机密钥时，输入原 Hub 访问密钥即可。
2. 新建或编辑标题、用户名、密码、网址、备注、标签及有限关联。搜索在解锁后的内存中匹配标题、用户名、网址、备注和标签；标签筛选为完整标签匹配，不创建服务端明文索引。
3. 表单只在内存中。保存时本机加密，直接向服务端提交密文。
4. 生成器默认 24 字符，支持 12–128 字符。密码默认遮蔽，详情弹窗与列表行内提供由点击触发的一键复制（用户名、密码）及「打开网址」（仅允许 `http:`/`https:` 外部链接，`target="_blank" rel="noopener noreferrer"`）；列表快捷操作不将密码明文写入 DOM 文本或 `data-*` 属性。浏览器拒绝复制时显示失败；网页不保证撤回系统剪贴板及其历史。
5. 主动锁定、退出、离开页面、无操作超时或收到新的加密头时清理可控明文与密钥引用。

字段限制以 UTF-8 字节计：单条 JSON 最多 64 KiB；标题 512、用户名 2048、密码 8192、网址 2048、备注 49152。提交标题不能为空；网址仅允许 `http`／`https` 且不含 URL 用户名／密码。最多 32 个不重复标签，每个 128 字节；最多 32 个不重复关联。关联保存为密文内的 `{kind,id}`，限定 `todo`、`event`、`project`、`finance`、`material`、`mail`，不会将秘密标题复制到其他模块或自动执行关联业务。服务器最多保存 10,000 个活条目。

## 离线与并发修改

离线仅能读取已经缓存的密文，必须在本机解锁。更新发生竞争时重新读取并核对。删除不复活旧 ID。创建新条目必须使用新 ID、revision 和 IV 重新加密，不能直接复制绑定旧 ID 的密文。

## HTTP API

所有业务请求沿用现有所有者认证、数据世代和同步协议合同；网页会话还使用 CSRF 保护。路径参数与 ID 采用现有 1–64 字符 ASCII 字母、数字、下划线或连字符规则。请求体拒绝未知字段；密码库及专用密文冲突入口限制为 128 KiB。

`Snapshot` 为 `{id,kind,version,deleted,data}`。`kind` 是 `header` 或 `item`；唯一头 ID 为 `vault-header`，不可删除。条目删除后保留墓碑且 `data:null`。下表中的 `HeaderData`、`ItemData` 是[固定密文外壳](#有限持久格式)，不接受明文条目或访问密钥。

| 方法与路径 | 输入 | 成功结果 |
|---|---|---|
| `GET /vault/status` | 无 | `{initialized,item_count,lock_state:"unknown",sequence}` |
| `GET /vault/header` | 无 | `{vault:Snapshot或null,sequence}`；未初始化也返回 200 |
| `POST /vault/header` | `{request_id,base_version:0,data:HeaderData}` | `{vault:Snapshot,sequence}` |
| `PUT /vault/header` | `{request_id,base_version,data:HeaderData}`，版本大于 0 | `{vault:Snapshot,sequence}` |
| `GET /vault/items` | 可选 `after`、`limit`（默认 25，范围 1–100）、`include_deleted`（默认 false） | `{items,has_more,next_after,sequence}`，按 ID 二进制顺序分页 |
| `GET /vault/items/{id}` | 条目 ID | `{vault:Snapshot,sequence}`；不存在为 404，已删除返回墓碑 |
| `POST /vault/items` | `{request_id,id,base_version:0,data:ItemData}` | `{vault:Snapshot,sequence}` |
| `PUT /vault/items/{id}` | `{request_id,base_version,data:ItemData}`，版本大于 0 | `{vault:Snapshot,sequence}` |
| `DELETE /vault/items/{id}` | `{request_id,base_version}`，版本大于 0 | `{vault:墓碑Snapshot,sequence}` |

密文列表每页采用包含响应外壳的 1 MiB JSON 字节预算，完整保留每个条目。`limit` 仅为条数上限；不足该条数也可能 `has_more:true`，此时用返回的 `next_after` 作为下一次 `after`，直到 `has_more:false`。

每次确认写入推进对象版本和全局序号。相同客户端／请求 ID 携带相同规范请求会返回原收据；更改内容后复用 ID 拒绝为 `idempotency_key_reused`。常见拒绝包括 `baseline_required`、`version_conflict`、`vault_not_initialized`、`vault_identity_mismatch`、`vault_item_deleted`、`vault_item_limit` 及格式错误。以 HTTP 状态和 `error` 处理，不将未知结果当成成功。

服务器只检查固定字段、参数、规范 Base64、长度、身份、版本与引用一致性；它没有解密密钥，不能验证 GCM tag 或明文语义。条目密文解码为 17–65,552 字节，头包装密文为 48 字节，IV 为 12 字节，KDF salt 为 16 字节。客户端在解密认证成功后继续校验明文。

## 访问密钥、备份与 MCP

**一把访问密钥对应两种用途。** 持有原始访问密钥的人可以登录并解密。持有登录凭证的人也能取得访问权限，但仅凭它无法还原密码库密钥。使用受信任的客户端，妥善保管原始密钥及其独立备份。

服务器备份保留加密头、条目密文、删除历史、请求收据和冲突决定。解密时需要创建该库的原始访问密钥。没有恢复码或服务端解密后门。`owner rotate` 只更新认证，不会重新加密既有条目，不能用它恢复密码库。本次开发未实现旧主密码库迁移和密钥轮换，勿用新版本覆盖旧实例。

MCP 只能读取非秘密状态。

## 安全算法与威胁边界

### 保护目标与算法密钥

本节规定网页版的加密参数与威胁模型，不包含浏览器扩展、系统或跨网站自动填充。仓库内 Android 客户端仍使用旧登录协议，请勿向旧客户端输入新密钥。详见[原生接入](native-clients.md)。

服务端保存密文、认证校验值及必要元数据。登录接口只接收派生的认证凭证，密码库派生材料、解密密钥及条目明文留在浏览器。服务器可见对象 ID、数量、密文长度、版本、删除标记和操作时序。

浏览器使用原生 Web Crypto。先用 HKDF-SHA256 从系统生成的高熵随机密钥派生两个用途不同的输出。保留原有每库随机盐和密钥包装格式，PBKDF2 的输入改为独立的 32 字节二进制派生结果。登录和 MCP 的精确定义见[认证合同](26-owner-access-sync-design.md#认证与同步身份)。

| 材料 | 本次固定规则 |
|---|---|
| 根密钥 | `phubk2_` 和 64 个小写十六进制字符组成的完整 ASCII 串。不得自行改用易猜的口令 |
| 密码库材料 | HKDF-SHA256，空 salt，info 为 `personal-hub/vault/v1` 的 ASCII 字节，输出 32 字节，导入为不可导出的 PBKDF2 CryptoKey |
| KEK | 以上述密码库材料执行 PBKDF2-HMAC-SHA256，600,000 次，16 字节独立随机 salt，派生 256 位 AES-GCM key；仅用于包装/解包数据密钥 |
| DEK | 初始化时 `crypto.getRandomValues` 生成独立 32 字节随机数据密钥；不直接用根密钥或 KEK 加密条目 |
| 加密 | AES-256-GCM，96 位随机 IV、128 位认证 tag；每次新的条目加密及包装都重新生成 IV |
| 格式 | 版本 1，只接受上述算法与参数，不读取服务端给出的任意算法/迭代次数；以后增加 KDF 参数需显式格式升级，不因慢设备自动降强度 |

salt/IV 不要求保密。PBKDF2 和 AES-GCM 参数由标准 Web Crypto 接口处理；随机值不能使用 `Math.random`、时间戳或计数器代替。每个已生成的密文请求完整冻结，网络重试复用该请求，而不是用旧 IV 加密修改后的内容。[PBKDF2 参数](https://developer.mozilla.org/en-US/docs/Web/API/Pbkdf2Params)、[AES-GCM 参数](https://developer.mozilla.org/en-US/docs/Web/API/AesGcmParams)

正常解锁直接把 wrapped-DEK 解包为 `extractable:false`、仅有 encrypt/decrypt 用途的 CryptoKey。初始化时只在短暂步骤使用可导出的 DEK；完成后清空可控字节数组、移除引用。`wrapKey` 要求被包的 key 可导出，因此不能假定日常不可导出的 key 可直接再次包装。[wrapKey 能力与限制](https://developer.mozilla.org/en-US/docs/Web/API/SubtleCrypto/wrapKey)

### 有限持久格式

密码库只有一个头对象和按 ID 独立版本的条目，不建立通用实体或密钥平台。

- 头对象：`format=1`、随机 `vault_id`、固定 `key_id`、KDF 名称/salt/iterations、wrap IV、wrapped-DEK、现有权威 version。`wrapped-DEK` 是 32 字节 DEK 加 GCM tag 的密文，原始 DEK/KEK 不保存。
- 条目外壳：`format=1`、vault_id、key_id、随机条目 ID、随机内容 revision ID、IV、密文、现有权威 version/deleted。标题、用户名、密码、URL、备注、标签及跨模块关联都放入同一加密 JSON，不创建服务器可搜索的明文索引。
- AAD 使用固定 UTF-8 JSON 数组编码。包裹密钥为 `["personal-hub-vault-wrap",1,vault_id,key_id,"PBKDF2","SHA-256",600000,salt_base64]`；条目为 `["personal-hub-vault-item",1,vault_id,key_id,item_id,revision_id]`。禁止从网络接受未经约束的 AAD 字符串。
- 内容 revision 与数据库 version 分开：前者随每次新加密随机产生，后者用于原有并发和幂等合同。这样完整冻结的密文请求不因服务端版本推进而被错误重新解释。AAD 防止把一个对象的密文换到其他 ID/密码库上，但不独自防止服务器重放该对象的旧有效版本。
- 单条解密后 JSON 最多 64 KiB、最多 10,000 个活条目；base64、IV、密文长度与固定字段在服务端和浏览器先校验。搜索及标签筛选只在解锁后的浏览器内存完成；锁定状态只显示数量和待同步状态。

接口使用一个 `vault` 同步类型，快照为 `{id, kind, version, deleted, data}`，`kind` 仅 `header`／`item`。唯一头 ID 为 `vault-header`，头不得删除；条目 ID 独立、已删除原 ID 不复活，删除快照的 `data` 为 `null`。以下为外壳结构示意，不是可直接提交的密文：

~~~json
{"format":1,"vault_id":"随机ID","key_id":"随机ID","kdf":{"name":"PBKDF2","hash":"SHA-256","iterations":600000,"salt":"标准base64"},"wrap":{"iv":"标准base64","ciphertext":"标准base64"}}
{"format":1,"vault_id":"同一密码库ID","key_id":"同一数据密钥ID","revision_id":"随机内容版本ID","iv":"标准base64","ciphertext":"标准base64"}
~~~

头 `data` 使用第一种，条目 `data` 使用第二种；条目 ID 来自快照外层并进入 AAD。Base64 使用标准字母表与规范 padding，解码再编码必须相同。mutation 的操作限定 `initialize {data}`、`rewrap {data}`、`put {data}`、`delete`，复用请求 ID、对象 ID、共同版本及幂等事务。初始化后 `vault_id/key_id` 不变。密文写入口与携带密文决定的专用冲突入口使用有限的 128 KiB 请求上限；其他业务不因此无限放宽。

解密先验证 GCM 认证标签，再解析 JSON 和校验明文。已有密码库解锁失败时保留密文，提示访问密钥不匹配或加密头损坏。手动解锁全程在本机完成，不发送解锁请求或校验摘要。

### 初始化与恢复规则

首次创建需要联网且拥有本次登录验证过的密码库材料。仅有 Cookie 时，页面先用同一把 Hub 访问密钥完成登录验证，避免把输入错误的密钥绑定到新库。用户明确确认后，先读取远端头，确认不存在才生成 `vault_id`、`key_id`、DEK 及加密头。服务器按唯一头和 `base_version=0` 提交。

头创建尚未确认时禁止创建条目。两端同时初始化只允许一端成功，另一端读取当前头并核对。结果未知时保留完整冻结请求，原样重试。确认后按实际同步到本机的加密头解锁。其他设备上的头版本发生变化时，本机在同步发现后立即锁定。

单凭登录凭证无法计算密码库材料、包装密钥或数据密钥。服务端更换登录校验值不会更换数据密钥，也不会使已泄露的旧密钥失效。请勿假定撤销会话或更新登录校验值能保护泄露前的密文。

### 条目写入、会话、生成与复制边界

每条记录使用对象版本与幂等回执。服务端检查密文外壳，客户端验证 AEAD。

- 不保存原始 Hub 访问密钥、登录派生凭证、KEK、DEK 或明文索引。IndexedDB 单独保存不可导出的密码库派生 CryptoKey，localStorage 只记录随机撤销标识与锁定期限等非秘密状态。
- 主动锁定、退出登录、`pagehide`、头版本变化、配置的无操作超时（默认关闭，可选 5 / 15 / 30 / 60 分钟）以及配置的页面隐藏策略（默认切屏不锁，也可在安全设置中选择 30 秒、15 秒宽限期或立即锁定）均清除可控明文 DOM/状态并移除 key 引用。计时器可能被浏览器暂停，每次显示/操作前及切回可见时再次核对截止时间与加密头版本。锁定同时推进内存会话 epoch，所有较早的异步派生/解密/搜索结果回到页面时必须丢弃，不能晚到后重新显示秘密。
- 每次新页面先在线验证 Hub 会话。自动解锁材料按随机会话证明的摘要匹配，接入密码库后绑定本机同步端、数据世代与加密头版本和标识。仅有入口授权或新开离线页面时不会自动解锁。主动锁定、策略锁定或退出会撤销本机材料。拥有此浏览器有效登录状态的人也可能读取密码库。
- 同源密码库标签页共享同步上下文，写入时在同一事务内核对本地修订。另一页已写入新版本时，旧页需刷新后再操作，以保留未确认请求。
- 生成器使用 `getRandomValues` 和拒绝取样，默认 24 字符，可选 12–128 字符；限制字符集时不产生模偏差。结果只放入本地编辑器，保存前仍未产生服务器明文。
- 密码默认遮蔽，用户明确选择才显示或复制。详情及列表快捷复制只在点击触发的 `navigator.clipboard.writeText` 中进行（列表快捷区不将密码明文写入 DOM 文本或 `data-*` 属性）；权限拒绝要显示失败，不记录内容、不静默改用网络。页面不能保证撤回剪贴板、操作系统历史或已读取内容，不承诺后台自动清空。[Clipboard API 限制](https://developer.mozilla.org/en-US/docs/Web/API/Clipboard/writeText)

### 网页信任边界与 MCP 隔离

生产必须 HTTPS；初始化前检测 secure context、`crypto.subtle` 和 `getRandomValues`，可用性不足时明确拒绝，不退回自制 JS 算法。已在本轮隔离浏览器验证核心交互，具体范围见下文；这不等于所有浏览器及后台时序都已验证。

Web Crypto 不阻止 XSS 或恶意同源代码调用解密、读取输入和已解密 DOM。恶意/被入侵的服务器可向下次访问分发窃密 JavaScript；HTTPS 保护传输而不证明服务器代码可信。五模块同源下，邮件/资料 HTML 的 XSS 也危及已解锁密码库；须保持无第三方运行时脚本、严格 CSP、禁止 eval/内联脚本、秘密文本用 textContent，邮件及上传 HTML 只能在禁止脚本且不授予同源的沙箱或下载响应中呈现。不能宣传能抵御主动恶意服务器。[Web Crypto 安全模型](https://www.w3.org/TR/2017/REC-WebCryptoAPI-20170126/#security-considerations)

有权限的浏览器扩展、开发者工具、恶意软件、截屏、剪贴板工具和拥有进程/系统权限的攻击者不在保护范围。`extractable:false` 不是防恶意同源 JS 的保险；JS 字符串、CryptoKey 的底层存储及垃圾回收也没有可靠的强制清零保证。锁定是减少页面暴露的产品行为，不是可证明的内存安全擦除。根密钥泄露会同时失去两种用途的保护。

MCP 只提供 `vault_status`，不暴露加密头、密文、密钥或解密工具。

### 实际验证与边界

- `scripts/check-vault-crypto.mjs` 覆盖 HKDF 用途分离、登录凭证不能解包、不可导出密钥的结构化克隆、错误密钥、密文／IV／tag／AAD 篡改、跨 ID 搬移拒绝、固定参数、明文结构及大小、生成器边界。
- 验证锁定后晚到的解密结果不能重新填充明文。
- 隔离浏览器使用模拟密钥检查首次创建、响应丢失后的原样重试、同一会话跨模块解锁、主动锁定、错误密钥和仅 Cookie 恢复。
- 对密码库写请求、浏览器 IndexedDB 及精确隔离数据库文件抽查，未发现所用测试明文标记。该结果是样本的泄漏边界证据，不是对所有输入、日志路径、浏览器扩展或系统内存的全面证明。
- 备份校验检查加密头、密文与历史一致性。客户端负责 AEAD 认证。

历史 IAB 多标签操作未作为真实隐藏触发或实等五分钟锁定的浏览器验收，相关行为由定向代码检查覆盖；切屏不锁、15 秒 / 30 秒隐藏宽限期及 5–60 分钟空闲超时策略边界维护在 `web/vault/secrets.js` 与 `scripts/check-vault-crypto.mjs` 中。密码库阶段验证也不代替整个五模块产品最终完整验收。
