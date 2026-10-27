# 财务合同与在线操作

本文件维护当前财务规则与 API；交付证据见[财务阶段报告](21-finance-delivery.md)。财务是独立内置领域，日历没有交易写权限或第二份账本。周期账单留待独立阶段。

## 金额、日期和账户

金额是固定 10^-8 的有符号 i64 单位，范围 -92233720368.54775808 至 92233720368.54775807。持久当前数据和历史快照 JSON 的金额字段编码为 i64 整数单位，finance_postings.delta 是 SQLite STRICT INTEGER；API 的 initial/amount/limit、余额及汇总均为十进制字符串。接受普通十进制和可选正负号，拒绝科学计数、空白、溢出及超过八位有效小数；多余尾零可消去。规范输出无正号、前导零、无意义尾零或负零。幂等比较使用类型化解析、金额规范输出和按端点 ID 排序的账户配置；文字不偷偷裁剪或重解释。

中间累计用受检 i128，不把跨多笔的总额压回 i64。普通概览在精确求和后以两位 HALF_UP 显示；详情、编辑和 API exact 保留有效精度。amount 对象形如 {"exact":"0.008","display":"0.01"}，display 不能回写。页面金额只经过字符串和 BigInt，不经过 JavaScript Number。八币种为 CNY、GBP、USD、EUR、JPY、HKD、SGD、AUD；不同币种独立累计，不自动折算。

财务“今天”固定为 Asia/Hong_Kong，使用同一服务端采样的 UTC as_of 转换，与 OS 本地时区及日历显示时区无关。交易创建和编辑都拒绝未来业务日期；分钟 HH:MM 独立保存，不额外禁止今天较晚的分钟。created_at/updated_at 是规范 UTC 纳秒审计时间，编辑保留创建时间。响应 reference 明示该口径；跨午夜后再次读取即可取得新日期，没有生产改时开关。

父账户含名称和 1–8 个币种配置；配置字段为稳定 id、currency、initial、start_date，同父账户不重复币种。初始金额可负，是起始日期当天全部交易之前的余额；此前未知，查询返回 null，不能当作零。未来起始日期允许保存配置，但不能提前记真实交易或调整。

端点 ID 由永久 finance_endpoints 注册为（父账户 ID，币种），以后不能换父账户或币种；要换币种须新建端点。开账金额、起始日期和名称可编辑。移除配置或删除父账户必须没有任何活交易引用（净贡献为零也仍算引用）。删除交易后可更改当前开账，但历史按当时配置解释；注册身份永不释放。所有候选变更在同一事务中检查引用、起始日期、最终余额和每个受影响历史日末余额，失败整体回滚。允许负余额，不做余额不足限制。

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

沿用[公共认证和设备授权](operations.md)，要求固定世代和同步协议 7。正文上限仍为 32 KiB。写入统一 POST /finance/commands：

~~~json
{"request_id":"unique-key","id":"stable-id","base_version":0,"operation":{"type":"put","data":{"type":"account","name":"示例账户","currencies":[{"id":"cny-endpoint","currency":"CNY","initial":"0","start_date":"2026-10-01"}]}}}
~~~

同一财务 ID 的 kind 在首次创建后固定，包括删除后；新 ID 用 base_version=0，编辑用已读取版本。put 创建或完整替换 account/transaction/budget；delete 操作为 {"type":"delete"}。成功推进版本并返回 finance 完整快照、sequence、reference_sequence；持久业务冲突返回 error、current 和参考序号。同键同规范请求重放原响应，同键异义为 idempotency_key_reused。

交易 data 形如：

~~~json
{"type":"transaction","kind":"expense","date":"2026-10-01","minute":"12:34","from":{"endpoint":"cny-endpoint","amount":"0.004"},"to":null,"category":"餐饮","note":"","included_in_budget":true}
~~~

预算 data 为 {"type":"budget","month":"2026-10","currency":"CNY","limit":"500"}。调整 operation 为 {"type":"adjust","endpoint":"cny-endpoint","account_version":1,"expected_balance":"100","target_balance":"98.5","date":"2026-10-01","minute":"12:34","note":"核对余额"}。调整金额由服务端计算，调用者不能直接创建 adjustment 交易。零差额响应 finance/sequence 为 null、unchanged=true，并保留 reference_sequence。

| GET | 结果与边界 |
|---|---|
| /finance/entries/{id} | 活的完整快照；账户同时给精确 balances；未知/已删 404 |
| /finance/accounts | after 为 ID seek，limit 默认 50、1–100；含账户、各端余额、has_more/next_after、参考序号和财务日期 |
| /finance/transactions | 下述 AND 筛选；页默认 50、1–100，页面固定 25 |
| /finance/categories | 当前真实活记录中的分类；含空分类，最多 1000 个，超限明确失败 |
| /finance/month?month=YYYY-MM | 完整月收支、分类及预算，与页面账单筛选独立 |

账单筛选参数：start_date/end_date（任意单边或双边，均包含整日；倒置拒绝），types（income,expense,transfer,adjustment 的无重复组合；省略全选，none 表示全部关闭），category（精确文字，空字符串可筛空分类），note（仅备注的字面子串，ASCII 大小写不敏感），account（父账户），exact_amount 或 min_amount/max_amount（含边界，需同时传 currency）。不填金额时 currency 不额外筛选。转账任一端须同时满足币种和金额，整笔只出现一次。业务日期直接比较规范公历字符串，没有隐藏的 UTC 日期边界转换。

排序为业务日期倒序、分钟倒序、ID BINARY 升序。先应用全部筛选，再按日期和币种精确累计普通收入/支出；daily 覆盖完整匹配集合，独立于明细页。未选收入时省略 income，未选支出时省略 expense；转账和调整无普通收支贡献。全部类型关闭明确返回空。

offset 页使用第一次响应的 reference_sequence 作为 at_sequence；后续页必须携带。统一全局序号改变就返回 409 finance_refresh_required，必须重读第一页，不能拼接不同快照或沿用旧合计。首个及每次页面查询的明细、总数、daily 在同一个认证事务中读取。offset 最多 100000。日期候选先经索引限定为最多 100000 笔，再筛其他条件；候选超限整体拒绝（即使备注无匹配），须缩小日期范围，不静默截断。完整同步不受这些筛选/限额限制。

## 页面与恢复

同服务 /finance 页面覆盖账户开账配置、账单新建/直接编辑/确认删除、专用调整和月预算。详情显示精确输入；列表金额两位。账单分页冻结已应用筛选，改控件后需应用；查询失败隐藏旧明细与合计，不能把旧结果冒充新条件。并发修改后须刷新第一页。账户清单按有界页读取并核对参考序号；页面最多加载 10000 个父账户，超限明确报错。

凭据仅在页面内存，同源请求、正式认证、安全头与日历复用；无运行时 CDN、离线队列、持久凭据或新框架。冲突保留输入并提供明确载入最新版本；网络/500 保留冻结原请求，在模态框内可按原键重试，未确认前禁止另写。退出或关闭页面清除内存，未确认时重新连接须先核对服务状态。

恢复后页面应用并确认 record/todo/event/series/finance 五种完整快照；finance 的 kind 明确为 account/transaction/budget，转账两端在一个快照。两页共用财务快照精确金额校验；旧协议明确拒绝。正常升级不换世代或撤销设备。备份格式仍为 1，严格支持 schema 4–11；旧备份私有升级后财务为空，原历史/收据不改。新财务备份按全局序号和每笔收据的参考序号重放，用当时账户设置检查业务日期、金额、引用、日末余额、删除、版本、投影和成功/冲突/零差额收据；最后与当前权威、端点注册及 postings 精确核对。恢复照常生成新世代并撤销旧设备，不另建财务备份或 AccountingApp 导入。

## 后续独立阶段

周期账单本轮没有规则、实例、页面或空表。后续可显示计划/到期/逾期，只由用户手动确认实际入账；到期不自动生成交易或改变余额、收支、预算。每月某日不存在时取月末，保持原锚点（31 日在二月落月末，三月回到 31 日）。逾期保持待处理。月卡等是否独立为“第三类”仍为候选，不预建类型或映射为现有转账/调整。其他暂缓范围以[产品范围](01-product-scope.md)为准。
