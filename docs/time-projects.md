# 日程：项目／时期与子任务

本合同维护项目／时期、任务归属、关联和子任务规则。多个执行时段及独立完成时间见[执行时段合同](time-execution.md)，重复待办与提醒见[重复待办合同](time-recurring-todos.md)，当前 schema 22／协议 14。[网页离线闭环](web-offline.md)已交付，实际工时仍为候选；项目阶段的验收仅证明该子范围，整个云服务器＋网页范围的交付证据见[固定清单](history/30-web-product-progress.md)。

## 页面与业务规则

在 /calendar 顶部进入“项目／时期”，创建项目或时期，选择树中的节点查看详情和直接归属／关联的任务。详情可编辑、移动、新建下级或在此新建任务。任务详情可查看／改变父任务、主要归属和多个关联，也可打开父任务、主要项目、直接子任务或新建子任务。任务在清单、项目详情与日历中始终引用同一 ID 和版本。

浏览器保留最近明确选中的项目／时期，重新读取当前有效项目后才恢复；已删除或不可用的选择清除，不伪造可用默认项。项目内任务可直接完成／取消完成，仍只改变当前任务，完成时间和并发处理见[执行时段合同](time-execution.md)。

- 项目和时期共享一类权威；kind 只区分展示含义，可编辑。每项有标题、可空描述、可空开始日期、可空结束日期及最多一个父项目／时期。两类可互为父级，根节点不限类型，防止自引用和间接循环。
- 日期为公历 YYYY-MM-DD；无日期、仅开始、仅结束和双端均可。双端要求开始不晚于结束，包含结束当天，同一天合法。日期表达范围，不自动生成日历事件，不限制下级或任务日期，也不推移任务计划／截止。
- 每个任务最多一个主要归属，可另关联最多 100 个不同项目／时期。主要归属可以同时出现在关联中；项目任务清单仍只显示该任务一次。关联数组排序持久化，重复 ID 拒绝。主要归属和关联均可清空。
- 每个任务最多一个父任务；允许多层子任务。父子各有自己的标题、完成、计划、截止和归属。完成或取消完成只改变当前任务；父任务可先完成。新子任务仅预填父任务，不继承归属、关联、时间或完成状态。
- 移动只修改当前项的父引用，已有下级随它保留层次；其他字段和下级状态不变。解除父关系使当前项成为根节点。任务移动不改主要归属，项目移动不改任务。
- 删除项目／时期前，须先移动／解除下级和全部任务引用；即使引用任务已完成，仍阻止删除。删除任务前，须先移动／解除直接子任务。阻止删除会返回明确原因，不执行级联，不自动解除其他对象。页面删除需再次确认；允许删除的项留下永久 tombstone，不能用同 ID 复活。
- 不存在或已删除的父级、主要归属、关联均拒绝。版本、引用检查、权威、历史、收据和冲突候选在同一认证事务提交，避免检查后被并发删除。

## 正式 API

沿用[运行指南](operations.md)的认证、固定世代、同步协议 14、request_id 和 base_version。创建 base_version=0；修改／删除必须提供所读版本。领域错误与原错误收据持久化，同键重试保持首次结果。

| 接口 | 正文／响应 |
|---|---|
| POST /projects | request_id、id、base_version、data；返回 project/sequence |
| GET /projects | 返回 projects；活项目按 ID 排序，最多 10000，超限 project_query_limit，不截断 |
| GET /projects/{id} | 返回完整 project；未知或已删为 404 project_not_found |
| PUT /projects/{id} | request_id、base_version、完整 data；返回 project/sequence |
| DELETE /projects/{id} | request_id、base_version；返回 tombstone/sequence |
| POST /todos | 原字段外可带 relations；同一事务创建任务及关系 |
| GET /todos?project_id=ID | 主要归属或关联的直接任务，去重，不递归汇总下级项目 |
| GET /todos?parent_id=ID | 直接子任务，不递归展开；可与 project_id、status、due、plan、time_zone 作 AND 筛选 |
| PUT /todos/{id}/relations | request_id、base_version、relations（必填，可 null）；只替换关系组 |
| PUT /todos/{id}/organized-details | request_id、base_version、title、completed、deadline、plan、relations；后三项必填，可 null，原子保存完整详情 |

项目 data 形状：

~~~json
{"kind":"period","title":"准备阶段","description":null,"start_date":null,"end_date":"2026-12-31","parent_id":null}
~~~

kind 为 project 或 period；标题沿用日程规则，描述最多 8192 UTF-8 字节。ID 沿用公共有限 ID 规则。project 快照为 id/version/deleted/data；删除后 data=null。

任务 relations 形状：

~~~json
{"parent_id":"task-parent","primary_project_id":"project-main","project_ids":["period-review","project-main"]}
~~~

parent_id 和 primary_project_id 可 null；project_ids 必须为数组。清除整个关系组传 null，快照省略 relations。旧任务继续省略该字段；旧 /details、/plan、/deadline、/title、/completion 等操作自动保留已有关系，不隐式清空。

主要约束错误：project_cycle、todo_cycle、project_parent_not_found、todo_parent_not_found、project_not_found、project_has_children、project_has_tasks、todo_has_children。请求形状、日期、ID 和重复关联等输入问题为 400；版本／引用状态约束为持久 409，并接入手动冲突处理。

## 同步、冲突和恢复

schema 15 追加 time_projects、project_requests 和 todo relations；保留迁移 1–14、旧请求／收据字节和原 sequence。旧待办没有归属、父关系或关联。正常迁移保留同步世代、身份和游标。项目使用独立版本和幂等命名空间；任务关系与任务本体共用版本。

项目在同步协议 9 引入：project 类型携带完整权威，todo 快照携带完整关系组。当前协议 14 的全部十种类型共享完整序列，旧协议拒绝，不能忽略关系或其他领域后确认流。跨页完成后核对父级、任务引用和循环，基线完成前禁止写入。

同任务不同字段仍手动决定；网页将完整 relations 作为一组选择，避免只取某个关联字段造成无意组合。项目冲突选择完整候选／保留远端；应用时重新执行正式关系约束。新增关系不改变冲突 API 1。

备份格式仍为 1，当前严格接受 schema 4–22。schema 15 的新增请求记录执行前 reference_sequence，按全局历史重建当时项目和任务关系，再核对成功／冲突收据。当前权威与最后历史、引用、循环、删除约束均检查。旧请求的 reference_sequence 保持 NULL，按原版本规则校验，不补写旧收据。恢复只升级已验证的私有副本，重建新世代与完整基线。

项目清单和任务清单保留明确 10000 项边界，当前网页加载这两份清单供树和关系选择使用；不提供无限量项目浏览、递归任务统计或批量级联操作。

## 项目阶段验证记录

2026-11-10 08:05:36 UTC 启动的 scripts/check-server.sh 最终通过：58 个单元测试、140 个进程／HTTP 场景，fmt、全目标严格 Clippy 和正常构建通过。新增 4 个综合场景复用原夹具，集中覆盖关系业务、旧任务迁移、跨页同步／手动冲突／备份恢复与真实 stdio MCP；原时间和记账断言保留。首次完整检查发现旧内存表及旧版本复制夹具的列数假设，更新为当前列和原迁移前缀后复验通过。

隔离浏览器实例实际验证项目／时期创建和移动、单端日期、从项目新建任务、多关联、子任务新增与解除、父子独立完成、被引用时阻止删除及解除后的删除。最终构建复核桌面与 390 像素窄屏、Tab 焦点、空格切换、Enter 保存和 Escape 关闭；文档及任务对话框无横向溢出。所有数据、凭据和进程均为本次临时夹具，未访问或升级用户体验库；未例行重跑历史性能矩阵。
