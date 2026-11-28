# 密码库：网页使用与正式接口

密码库入口为 `/vault`。它是内置模块，与日程、记账使用同一所有者访问保护和全局同步序号；主密码及加解密始终留在浏览器。安全算法、威胁边界与恢复规则见 [密码库安全合同](vault-security.md)，公共离线机制见 [网页离线状态](web-offline.md)。

当前运行版本为 schema 22、同步协议 14、冲突 API 1、备份格式 1。密码库在 schema 18／协议 12 引入；旧迁移、历史请求及原收据不改写。旧协议客户端须更新，不能跳过密码库或其他领域变化继续推进同步游标。

## 网页操作

1. 用站点访问密钥登录。首次建立密码库需联网，设置并确认独立主密码；初始化确认前不能创建条目。随后输入主密码在本机解锁。页面重载默认锁定。
2. 新建或编辑标题、用户名、密码、网址、备注、标签及有限关联。搜索在解锁后的内存中匹配标题、用户名、网址、备注和标签；标签筛选为完整标签匹配，不创建服务端明文索引。
3. 有效格式修改会自动加密保存为本机草稿；“只保存加密草稿”用于明确保存。页面显示是否已完成加密。无效网址等未保存内容在锁定时会被清除。点击“明确提交到服务器”才写入权威数据；草稿和重连都不会自动提交。
4. 生成器默认 24 字符，支持 12–128 字符。密码默认遮蔽，显示和复制均由用户点击触发。浏览器拒绝复制时显示失败；网页不保证撤回系统剪贴板及其历史。
5. 主动锁定、退出、页面离开、五分钟无操作或收到新的加密头版本都会清除可控明文和密钥引用。页面隐藏时默认立即锁定，也可在安全设置中明确选择 15 秒或 30 秒宽限期。当前解锁会话只解密新条目或版本变化的条目。锁定后保留已经保存的密文草稿和未确认请求。

字段限制以 UTF-8 字节计：单条 JSON 最多 64 KiB；标题 512、用户名 2048、密码 8192、网址 2048、备注 49152。提交标题不能为空；网址仅允许 `http`／`https` 且不含 URL 用户名／密码。最多 32 个不重复标签，每个 128 字节；最多 32 个不重复关联。关联保存为密文内的 `{kind,id}`，限定 `todo`、`event`、`project`、`finance`、`material`、`mail`，不会将秘密标题复制到其他模块或自动执行关联业务。服务器最多保存 10,000 个活条目。

## 离线与并发修改

曾完整同步的浏览器可离线打开静态网页、输入主密码解开缓存密文，并为多个条目分别保存加密草稿。此时登录状态尚未在线验证；首次初始化、主密码重包、删除及服务器提交需联网。显式退出会关闭同站其他模块的本机访问；联网后重新登录才能再次读取保留内容。

恢复草稿使用保存时的原对象 ID 和共同版本，不偷换为远端最新版本。服务器同对象已变化时保留共同旧值、本地候选、冲突时服务器值及现在服务器值；在密码库页面解锁后比较，选择整项或逐字段结果，再以新 revision 和 IV 加密提交。不同条目的草稿互不覆盖，确认成功只清除对应修订。

删除不复活原 ID。删除与修改冲突需要保留当前值，或将本地候选解密后以新条目 ID、新 revision 和新 IV 重新加密创建。未知提交结果冻结完整密文请求及请求 ID；联网后原样重试，不能修改原请求后复用请求 ID。

## HTTP API

所有业务请求沿用现有所有者认证、客户端证明、数据世代和同步协议合同；网页会话还使用 CSRF 保护。写请求须先完成客户端基线。路径参数与 ID 采用现有 1–64 字符 ASCII 字母、数字、下划线或连字符规则。请求体拒绝未知字段；密码库及专用密文冲突入口限制为 128 KiB。

`Snapshot` 为 `{id,kind,version,deleted,data}`。`kind` 是 `header` 或 `item`；唯一头 ID 为 `vault-header`，不可删除。条目删除后保留墓碑且 `data:null`。下表中的 `HeaderData`、`ItemData` 是 [固定密文外壳](vault-security.md#有限持久格式)，不接受明文条目或主密码。

| 方法与路径 | 输入 | 成功结果 |
|---|---|---|
| `GET /vault/status` | 无 | `{initialized,item_count,unresolved_conflict_count,lock_state:"unknown",sequence}` |
| `GET /vault/header` | 无 | `{vault:Snapshot或null,sequence}`；未初始化也返回 200 |
| `POST /vault/header` | `{request_id,base_version:0,data:HeaderData}` | `{vault:Snapshot,sequence}` |
| `PUT /vault/header` | `{request_id,base_version,data:HeaderData}`，版本大于 0 | `{vault:Snapshot,sequence}` |
| `GET /vault/items` | 可选 `after`、`limit`（默认 25，范围 1–100）、`include_deleted`（默认 false） | `{items,has_more,next_after,sequence}`，按 ID 二进制顺序分页 |
| `GET /vault/items/{id}` | 条目 ID | `{vault:Snapshot,sequence}`；不存在为 404，已删除返回墓碑 |
| `POST /vault/items` | `{request_id,id,base_version:0,data:ItemData}` | `{vault:Snapshot,sequence}` |
| `PUT /vault/items/{id}` | `{request_id,base_version,data:ItemData}`，版本大于 0 | `{vault:Snapshot,sequence}` |
| `DELETE /vault/items/{id}` | `{request_id,base_version}`，版本大于 0 | `{vault:墓碑Snapshot,sequence}` |

密文列表每页采用包含响应外壳的 1 MiB JSON 字节预算，完整保留每个条目。`limit` 仅为条数上限；不足该条数也可能 `has_more:true`，此时用返回的 `next_after` 作为下一次 `after`，直到 `has_more:false`。全局 `/sync/changes` 同样以 1 MiB 为目标，但首个历史项单独超预算时完整返回；同步客户端按 `next_cursor` 续读，并在持久保存本页后才 ACK，不能用列表条数或 `high_watermark` 推进游标。

每次确认写入推进对象版本和全局序号。相同客户端／请求 ID 携带相同规范请求会返回原收据；更改内容后复用 ID 拒绝为 `idempotency_key_reused`。常见拒绝包括 `baseline_required`、`version_conflict`、`vault_not_initialized`、`vault_identity_mismatch`、`vault_item_deleted`、`vault_item_limit` 及格式错误。以 HTTP 状态和 `error` 处理，不将未知结果当成成功。

服务器只检查固定字段、参数、规范 Base64、长度、身份、版本与引用一致性；它没有解密密钥，不能验证 GCM tag 或明文语义。条目密文解码为 17–65,552 字节，头包装密文为 48 字节，IV 为 12 字节，KDF salt 为 16 字节。客户端在解密认证成功后继续校验明文。

## 冲突专用入口

冲突列表仍使用 `GET /sync/conflicts`。普通 `GET /sync/conflicts/{id}` 对密码库仅返回身份／版本元数据与 `browser_required:true`，不携带密文正文、原命令或决定正文；普通 `/decision` 和 `/apply` 拒绝密码库。

- `GET /vault/conflicts/{id}` 返回冲突 API 1 的完整密文候选及已保存决定，只供密码库页面本机解密比较。
- `POST /vault/conflicts/{id}/decision` 接收 `{decision_id,expected_version,action,confirm:true,command?}`。`action` 为 `keep_remote`、`submit` 或 `recreate`；保留当前值不带 `command`。
- `command` 使用 `{request_id,vault_object_id,base_version,operation}`，操作标签为 `initialize`、`rewrap`、`put` 或 `delete`。这是内部命令／冲突决定格式，与上表路径专用 HTTP 请求体不同。提交决定时请求 ID 与决定 ID 对齐，采用当前版本；重新创建采用新对象 ID 和版本 0。
- `POST /vault/conflicts/{id}/apply` 接收 `{decision_id}`，按原决定执行并再次检查当前版本；保存决定本身不等于执行成功。

头冲突只能保留当前头，或用当前可解锁的头重新设置主密码。后者必须输入当前主密码，读取最新头并产生新的 salt／IV，不能直接采用旧 wrap。条目重新创建也不能复制绑定旧 ID 的密文，必须在浏览器重新加密。

## 主密码、备份与 MCP

修改主密码需要联网并再次输入当前主密码，只重新包装同一个 DEK，不重写条目。**它不是数据密钥轮换，不能撤销持有旧主密码和旧包装密钥的人。** 新头同步到已解锁页面后立即锁定，离线页面只能重连后获知。

现有备份／恢复入口包含加密头、全部条目密文、删除历史、请求收据及冲突决定；恢复后需使用该备份对应的主密码。旧备份可能仍需旧主密码。没有恢复码、服务器主密钥托管或管理员解密后门；站点访问密钥重置不解密密码库。服务端备份校验验证外壳与历史一致性，不声称已解密认证内容。

密码库专有 MCP 能力仅为只读 `vault_status`。MCP 不输入主密码、不解锁、不读写或搜索秘密、不生成或复制密码，也不提交密码库冲突决定。适配器的密码库同步缓存只保留非秘密身份／版本元数据。详情见 [MCP 合同](mcp.md)；本阶段实际验证及未覆盖的浏览器时序边界见 [安全合同](vault-security.md#实际验证与边界)。
