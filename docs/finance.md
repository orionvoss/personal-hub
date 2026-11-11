# 记账合同与网页操作

本文件集中维护当前记账规则与 API；记账基础交付证据见[阶段 21](history/21-finance-delivery.md)，周期账单实测见[阶段 22](history/22-recurring-bills-delivery.md)。记账是独立内置模块，日程没有交易写权限或第二份账本。`finance` 路径及持久标识保持；正式模块名称为“记账”，见[产品范围](01-product-scope.md)。

AI 接入复用本文件的正式 API，不直接访问 SQLite。账户、普通交易、预算、专用调整和周期计划/账期均可经本地 MCP 操作；明确确认、局部字段保留、跨工具禁写、原请求重试和专用设备边界见 [MCP 工具合同](mcp.md)。每笔动账由用户自己操作，或由 AI 按用户明确指令操作；周期账单须明确要求确认后入账。

## 金额、日期和账户

金额是固定 10^-8 的有符号 i64 单位，范围 -92233720368.54775808 至 92233720368.54775807。持久当前数据和历史快照 JSON 的金额字段编码为 i64 整数单位，finance_postings.delta 是 SQLite STRICT INTEGER；API 的 initial/amount/limit、余额及汇总均为十进制字符串。接受普通十进制和可选正负号，拒绝科学计数、空白、溢出及超过八位有效小数；多余尾零可消去。规范输出无正号、前导零、无意义尾零或负零。幂等比较使用类型化解析、金额规范输出和按端点 ID 排序的账户配置；文字不偷偷裁剪或重解释。

中间累计用受检 i128，跨多笔的总额也保持精确。API 金额对象仍同时返回精确 `exact` 和两位 HALF_UP 舍入的 `display`，例如 `{"exact":"0.008","display":"0.01"}`。页面的账户余额、账单明细、每日及月汇总显示精确值，少于两位小数时补零。金额由十进制字符串呈现。八币种为 CNY、GBP、USD、EUR、JPY、HKD、SGD、AUD，各币种独立累计。

记账参考日期是服务端按 Asia/Hong_Kong 计算的今天，使用同一服务端采样的 UTC as_of 转换，与 OS 本地时区及日历显示时区无关。交易创建和编辑都拒绝未来业务日期；分钟 HH:MM 独立保存，不额外禁止今天较晚的分钟。created_at/updated_at 是规范 UTC 纳秒审计时间，编辑保留创建时间。响应 reference 明示该口径；跨午夜后再次读取即可取得新日期，没有生产改时开关。

父账户含名称和 1–8 个币种配置；配置字段为稳定 id、currency、initial、start_date，同父账户不重复币种。初始金额可负，是起始日期当天全部交易之前的余额；此前未知，查询返回 null，不能当作零。未来起始日期允许保存配置，但不能提前记真实交易或调整。

端点 ID 由永久 finance_endpoints 注册为（父账户 ID，币种），以后不能换父账户或币种；要换币种须新建端点。开账金额、起始日期和名称可编辑。移除配置或删除父账户必须没有任何活交易引用（净贡献为零也仍算引用）；存在性检查使用端点索引命中首条分录即停止，无需累计全部历史。删除交易后可更改当前开账，但历史按当时配置解释；注册身份永不释放。所有候选变更在同一事务中检查引用、起始日期、最终余额和每个受影响历史日末余额，失败整体回滚。允许负余额，不做余额不足限制。

## 交易和预算

| 类型 | 有效端 | 余额 | 普通收支 / 预算 |
|---|---|---|---|
| income | to | 收款增加 | 收入；不耗预算 |
| expense | from | 付款减少 | 支出；标志开启才耗预算 |
| transfer | from + to | 整笔两端更新 | 均不进入 |
| adjustment | 单端，由差额正负决定 | 保存漏记补记差额 | 均不进入 |

有效端金额严格为正，引用具体端点；同币种转账两端金额严格相等，跨币种保存各自实际金额。同父账户不同币种可互转，同一端点不能自转。编辑和删除始终撤销原整笔贡献后应用新贡献，业务日期和分钟可改。分类是最长 256 UTF-8 字节的简单文字，备注最长 8192 字节；提供建议与自定义输入，不建立分类平台。

余额调整使用 adjust 操作，在认证事务内同时校验目标端点的父账户版本、expected_balance 和当前余额，再计算 target_balance 减去撤销旧调整后的余额。可编辑目标余额、端点、日期、分钟和备注；移动端点也原子撤销旧端贡献。新增零差额不产生权威或 sequence，只保存严格可重放的 unchanged 收据；已有调整编辑成零差额则永久删除旧调整。调整只能经专用入口编辑，不能改成普通交易，普通交易也不能伪装成调整。

月预算按 YYYY-MM + 币种唯一，保存正数上限。included_in_budget 缺省 true；只有标志开启的普通支出计预算，关闭仍计余额、普通支出和每日合计。超支不阻止保存。初始金额、转账和调整均不算收支。月查询返回八币种的收入、支出、结余、预算/已用/剩余及普通收支分类合计。

## HTTP

沿用[所有者访问密钥和独立客户端上下文](operations.md)，要求固定世代和同步协议 14。正文上限仍为 32 KiB。统一使用 POST /finance/commands 写入。

~~~json
{"request_id":"unique-key","id":"stable-id","base_version":0,"operation":{"type":"put","data":{"type":"account","name":"示例账户","currencies":[{"id":"cny-endpoint","currency":"CNY","initial":"0","start_date":"2026-10-01"}]}}}
~~~

同一记账 ID 的 kind 在首次创建后固定，包括删除后；新 ID 用 base_version=0，编辑用已读取版本。put 创建或完整替换 account/transaction/budget；delete 操作为 {"type":"delete"}。成功推进版本并返回 finance 完整快照、sequence、reference_sequence；持久业务冲突返回 error、current 和参考序号。同键同规范请求重放原响应，同键异义为 idempotency_key_reused。

交易 data 形如：

~~~json
{"type":"transaction","kind":"expense","date":"2026-10-01","minute":"12:34","from":{"endpoint":"cny-endpoint","amount":"0.004"},"to":null,"category":"餐饮","note":"","included_in_budget":true}
~~~

预算 data 为 {"type":"budget","month":"2026-10","currency":"CNY","limit":"500"}。调整 operation 为 {"type":"adjust","endpoint":"cny-endpoint","account_version":1,"expected_balance":"100","target_balance":"98.5","date":"2026-10-01","minute":"12:34","note":"核对余额"}。调整金额由服务端计算，调用者不能直接创建 adjustment 交易。零差额响应 finance/sequence 为 null、unchanged=true，并保留 reference_sequence。

| GET | 结果与边界 |
|---|---|
| /finance/entries/{id} | 活的完整快照；账户同时给精确 balances；未知/已删 404 |
| /finance/accounts | after 为 ID seek，limit 默认 50、1–100；含账户、各端余额、has_more/next_after、参考序号和记账日期 |
| /finance/transactions | 下述 AND 筛选；页默认 50、1–100，页面固定 25 |
| /finance/categories | 当前真实活记录中的分类；含空分类，最多 1000 个，超限明确失败 |
| /finance/month?month=YYYY-MM | 完整月收支、分类及预算，与页面账单筛选独立 |

账单筛选参数：start_date/end_date（任意单边或双边，均包含整日；倒置拒绝），types（income,expense,transfer,adjustment 的无重复组合；省略全选，none 表示全部关闭），category（精确文字，空字符串可筛空分类），note（仅备注的字面子串，ASCII 大小写不敏感），account（父账户），exact_amount 或 min_amount/max_amount（含边界，需同时传 currency）。不填金额时 currency 不额外筛选。转账任一端须同时满足币种和金额，整笔只出现一次。业务日期直接比较规范公历字符串，没有隐藏的 UTC 日期边界转换。

排序为业务日期倒序、分钟倒序、ID BINARY 升序。先应用全部筛选，再按日期和币种精确累计普通收入/支出；daily 覆盖完整匹配集合，独立于明细页。未选收入时省略 income，未选支出时省略 expense；转账和调整无普通收支贡献。全部类型关闭明确返回空。

offset 页使用第一次响应的 reference_sequence 作为 at_sequence；后续页必须携带。统一全局序号改变就返回 409 finance_refresh_required，必须重读第一页，不能拼接不同快照或沿用旧合计。首个及每次页面查询的明细、总数、daily 在同一个认证事务中读取。offset 最多 100000。日期候选先经索引限定为最多 100000 笔，再筛其他条件；候选超限整体拒绝（即使备注无匹配），须缩小日期范围，不静默截断。完整同步不受这些筛选/限额限制。

## 页面与恢复

同服务 /finance 页面覆盖账户开账配置、账单新建／编辑／确认删除、专用调整和月预算。编辑器标题可通过辅助技术识别。日期越界时在表单内显示记账参考日期，窄屏编辑器的操作区随对话框保持可达。账单分页冻结已应用筛选，改控件后需应用。查询失败隐藏旧明细与合计，并发修改后须刷新第一页。账户清单按有界页读取并核对参考序号，页面最多加载 10000 个父账户。

普通录入按类型、实际金额与账户币种、分类和业务日期排列，打开后直接聚焦实际金额；新建的分钟、备注及预算设置按需展开，完整编辑和草稿恢复仍展开这些原字段。Tab 逐项移动，Ctrl/Cmd+Enter 走与保存按钮相同的原生校验、提交锁和正式命令；折叠区中的无效字段会先展开。

此浏览器按同步世代、收入／支出／转账分别保留上次可靠保存后的账户币种。打开在线表单先重读账户和服务器参考日期，只恢复仍存在、币种一致且业务日期已开账的端点；切换类型按当前表单日期检查，空或无效日期不自动选择。修改日期使自动选中的账户失效时清空该选择并提示，保留已输入金额；用户手选及原编辑／草稿字段不自动替换。偏好不保存金额、日期、分类或备注，不改变 MCP 输入。离线参考日期与浏览器香港今天不同则新建日期留空，要求明确输入，并在重连后依原草稿核对。

流水上的“再记一笔”建立独立新建表单，只复用该笔的类型、可用账户币种、分类和预算选择；两端金额和备注均清空，业务日期重置为当前参考日，分钟使用当前香港时间。不会复制可能在备注里的交易对象，余额调整不提供此入口。打开、恢复偏好、关闭表单或重连均不会入账；必须填写实际金额、核对日期并明确保存，继续使用固定新建 ID、版本、持久原请求及幂等机制。日期或账户在编辑期间变化仍由正式服务器规则校验，不自动换币或重算金额。

日程和记账共享所有者登录，各有独立同步上下文。记账编辑器与冲突面板共用页面的持久请求协调器，网络中断、500、超时或回执无法核对时保留原请求。账户币种配置、交易经济字段成组选择，结果仍由正式记账规则校验。登录、续接和手动决定见[认证与冲突合同](26-owner-access-sync-design.md)。

恢复后页面按协议 14 应用并确认 record/todo/event/series/finance/project/todo_series/vault/mail/material 十种完整快照。finance 的 kind 为 account/transaction/budget/bill_plan/bill_period，转账两端同一快照。正常密钥转换保留世代、原客户端进度与业务收据。备份格式 1 当前严格支持 schema 4–21，schema 4–10 私有升级后记账为空，schema 11 的周期账单为空。备份按全局序号和每笔收据参考序号重放记账规则，对照当前权威、端点及 postings。当前态扫描同时复用原始 JSON 核对规范编码，不逐对象重新查询，也不只比较解析后的数值。schema 13 起核对冲突候选和决定。恢复产生新世代并撤销旧客户端和会话，新登录与独立上下文完成完整基线后才开放写入。

## 周期账单：已确认的首期范围

每月一次，普通支出或收入。以首期月份和 1–31 日原始锚点确定首期；结束可不设，或设包含当天的结束日期。某月没有指定日时取月末，三月等后续月份仍使用原锚点。首期月份创建后固定。计划可从过去开始，全部过去各期保留待处理；计划可使用未来日期。任何查询、到期、翻页、刷新、启动或重启均不生成实际交易，不影响余额、普通收支、每日合计或预算。

未处理期到期日大于记账参考日期为 future，等于今天为 due，小于今天为 overdue；pending 是 due 与 overdue 的并集。按一次采样的 UTC as_of 和 Asia/Hong_Kong 今天判断，分钟不参与到期分类。只有 due/overdue 可以手动确认或跳过。界面默认真实业务日期为记账参考日期、分钟 12:00，实际金额和账户沿用当期计划；用户可以修改日期、分钟、金额、同币种有效账户、分类、备注、预算标志。日期仍须不晚于记账参考日期，允许今天较晚的分钟。

直接编辑计划的名称、锚点、类型、币种端点、金额及默认字段，自下一个自然月生效；首期在更远未来时自首期月份生效。本月和过去各期保留原规则和默认信息。尚未生效的同一月份规则可以被下一次编辑替换；历史日志仍保留每次编辑。结束日期属于对应规则版本，不回写旧月份，编辑时不能早于该版首期到期日。要立即停止应使用“结束计划”。

跳过是不可撤销的独立处理事实，不产生交易。结束不可恢复，停止到期日在今天之后的期，今天及以前的待处理继续可处理；已处理期保留。永久删除计划取消全部未处理期，包括逾期；已确认、跳过及真实交易保留。已删除计划 ID 不复活。暂停/恢复、撤销跳过、提前确认、日/周/年、每 N 周期、周期转账不在首期。

## 周期权威、身份与关联交易

finance_entries 新增有限 kind=bill_plan 和 bill_period。计划包含固定首期、按生效月份排序的完整规则段及可空 ended_on；每段保留 Terms 和结束日期。计划最多 256 段，完整计划 JSON 最多 256 KiB；超限明确拒绝，须结束旧计划并新建。规则查询按月份算术直接定位，遇排除区间跳到下一规则段，不从起点逐日展开。

未处理期是只读推导，version=0，不提前保存无限实例。单期键为 SHA-256(UTF-8 的 `bill-period-v1`、NUL、计划 ID、NUL、YYYY-MM)，不依赖可修改的到期日期。首次跳过/确认保存 version=1 的永久处理事实：计划 ID、月份、原到期日、当时计划版本、完整 Terms、UTC 处理时间和 handling。处理事实不能编辑、删除或重新确认。数据库另以计划 ID+月份唯一索引约束身份。

确认生成的交易 ID 使用同一编码和 `bill-transaction-v1` 域标签。若该 ID 已被占用则拒绝，不覆盖任何现有交易。handling=confirmed 保存该交易 ID 和首次真实 TransactionData，交易关联有唯一索引。handling=skipped 没有真实交易。

首次确认后，关联真实交易仍可通过现有交易入口编辑或永久删除，继续沿用全部现有交易合同；即使改类型、账户或币种也不重解释原账期。账期展示当前交易，同时保留原计划与首次入账信息。删除交易后显示“已确认／交易已删除”，真实贡献撤销，账期仍不可再次确认。删除或结束计划不删除真实交易。无需用当前规则猜回旧账期，严格备份按当时历史规则和账户设置核对。

默认端点失效时明确提示，保留待处理，不自动替换；用户可显式选择同币种有效账户。确认检查所选账户版本，拒绝陈旧规则、账期版本、账户设置、失效端点、起始日期和余额溢出；不做自动币种折算。

## 周期命令与多权威收据

继续 POST /finance/commands，外围 request_id/id/base_version 不变；不直接 put 账单权威。下列 type 均为 operation.type：

| 命令 | id / base_version | 额外字段 |
|---|---|---|
| create_bill | 新计划 ID / 0 | start_month、terms、end_date（可 null） |
| edit_bill | 计划 ID / 当前版本 | terms、end_date（可 null）；不接收新的首期 |
| end_bill | 计划 ID / 当前版本 | 无；再次结束可得到无变更成功收据 |
| delete | 计划 ID / 当前版本 | 现有永久删除操作 |
| skip_bill | 稳定账期 ID / 0 | plan_id、plan_version、month |
| confirm_bill | 稳定账期 ID / 0 | plan_id、plan_version、month、account_version、transaction |

terms 严格包含 name、day（整数 1–31）、kind（expense/income）、currency、endpoint、amount（精确字符串）、category、note、included_in_budget。transaction 使用现有 TransactionData 的字段，包含 kind/date/minute/from/to/category/note/included_in_budget，没有 data.type；kind 必须符合该期计划、币种必须相同。创建示例：

~~~json
{"request_id":"bill-create","id":"rent","base_version":0,"operation":{"type":"create_bill","start_month":"2026-10","terms":{"name":"房租","day":31,"kind":"expense","currency":"CNY","endpoint":"cny-endpoint","amount":"1000.00000001","category":"居住","note":"","included_in_budget":true},"end_date":null}}
~~~

新账单命令成功响应保留 finance（目标快照）、sequence（最后序号）、reference_sequence，并增加 changes=[{sequence,finance},...]。确认顺序固定为真实交易、账期事实，两个连续全局序号；其他账单写命令为一个快照。再次结束没有新快照/序号：finance=null、sequence=null、unchanged=true、changes=[]，仍保存参考序号及时间。普通记账旧命令和旧收据形状不改；删除计划沿用原单快照收据。

全部规则判断、两个权威、分录投影、关联、版本、历史、finance_requests 收据及 sqlite_sequence 在同一认证事务内提交或回滚。不同请求键/设备竞争同一期仍只能首次处理；同键同规范内容重放首次响应，同键异义拒绝。业务冲突持久保存 current、error、reference_sequence；SQL/500 不保存失败收据，原请求可重试。

同步 entity_type 仍为 finance，不新增独立流或游标。客户端按各 changes.sequence 应用每个完整快照；单期可能在下一同步页，不能用响应最后序号跳过前一个快照，不能在完整基线结束前宣称关联齐全。两页和共享模拟终端识别五种记账 kind。当前协议 9 阻止旧客户端忽略项目或任务关系后确认完整流；记账五种 kind 的既有语义保持。

格式 1/schema 12 重放每个命令的完整效果，逐项比较连续历史、来源设备、全部快照、当前权威、原始关联交易及所有成功/冲突/无变更收据；统一收据覆盖按 changes 中的每个序号计数，拒绝遗漏、重复或伪造覆盖。schema 4–11 继续使用各自精确结构和旧操作边界，schema 11 不接受任何新账单命令，即使只有冲突收据。迁移 12 原子重建有限 kind 约束及相关表/索引，逐行保留旧全局序号、请求、收据和记账数据；正常升级不换世代或撤销设备。

## 周期查询与页面

| GET | 合同 |
|---|---|
| /finance/bills | 计划 ID seek；after、limit（默认 25，1–100）、include_deleted、at_sequence；包含已结束计划 |
| /finance/bill-periods | status=pending/due/overdue/future/processed，默认 pending；可选 plan_id、start_date/end_date（到期日，含两端），limit 默认 25、1–100 |
| /finance/bills/{id}/periods/{YYYY-MM} | 计划快照、当期计划/状态、所选版本、端点可用性、首次处理事实及当前关联交易；已删除计划仍可读已处理期 |

账期页按到期日、稳定账期 ID 升序，返回 periods/has_more/next/reference/reference_sequence/bounds/examined，没有把本页数量当成总量。future 省略结束日时按分页延展；API 公历范围为 1–9999 年。pending 默认不包含未来，processed 包括跳过及交易已删除。已删除计划无未处理期，但其处理记录仍可按全局或计划 ID 查询。

后续账期页带 next.after_date/after_id、at_sequence、at_today；计划后续页带 after/at_sequence。全局序号或账期查询的香港今天变化时返回 finance_refresh_required，须从第一页重读，禁止拼接不同基准。每次查询在同一认证事务采样一次 reference。规则窗口可直接定位多年后的月份。

未处理查询最多组合 1000 个活计划、检查 100000 次候选；超限整体拒绝，可指定计划或缩小日期范围。每个计划只检查足够本页和 has_more 的候选，用有界堆保留全局最早的 limit + 1 个轻量候选（日期、账期 ID、月份及计划位置），按原排序取出后仅为最终返回项构造完整投影；examined 仍计算实际检查过的候选。已处理查询按日期索引分页，额外一项仅判断 has_more。候选限额、筛选、后续页游标和完整响应字段不变。这些限制不作用于统一同步。正常规模实测及线性成本见阶段 22，不设虚假的恒定性能保证。

/finance 的周期区覆盖计划创建/直接编辑/结束/两步删除、状态筛选、第一页/下一页、详情、两步跳过、手动确认及关联交易编辑。翻页使用冻结的已应用筛选，状态与范围、页面数量及更多结果均明确。计划金额、首次实际金额、当前真实交易分别展示，八位精度保持。版本冲突保留输入并可载入最新版本；未知结果冻结原请求，模态框内可按原键重试。窄屏长 ID 换行，标题聚焦、Tab、Enter/Escape 和删除确认均沿用当前原生页面能力。

月卡等是否独立为“第三类”仍未决定，没有预建类型、空表或映射。投资、摊销、借还、报销、提醒调度、通知/推送、正式离线客户端及日历新业务不在本轮。
