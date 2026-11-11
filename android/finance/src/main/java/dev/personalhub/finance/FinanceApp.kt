package dev.personalhub.finance

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.platform.testTag
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.personalhub.shared.HubRepository
import org.json.JSONObject

@Composable fun FinanceApp(repo: HubRepository) {
    val vm: FinanceViewModel = viewModel(factory = FinanceViewModel.factory(repo))
    val state by repo.state.collectAsState()
    LaunchedEffect(state.revision, state.connected, state.contextId) { vm.contextChanged(state.contextId); if (state.connected || state.offline) vm.refresh() }
    var filters by rememberSaveable { mutableStateOf(false) }
    var showDrafts by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            listOf("流水", "账户", "汇总", "账期").forEachIndexed { index, label ->
                FilterChip(vm.tab == index, { vm.chooseTab(index) }, label = { Text(label) }, modifier = Modifier.weight(1f))
            }
        }
        if (vm.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        vm.error?.let { Text(it, Modifier.padding(horizontal = 16.dp, vertical = 6.dp), color = MaterialTheme.colorScheme.error) }
        if (vm.savedDrafts.isNotEmpty() && vm.form == null) TextButton({ showDrafts = true }, Modifier.padding(horizontal = 8.dp)) { Text("本机草稿 ${vm.savedDrafts.size} 份") }
        when (vm.tab) {
            0 -> HistoryPage(vm, { filters = true })
            1 -> AccountsPage(vm)
            2 -> SummaryPage(vm)
            else -> BillsPage(vm)
        }
    }
    if (filters) FinanceFilters(vm.filter, vm, { filters = false }) { vm.applyFilter(it); filters = false }
    vm.form?.let { key(it.s("id")) { FinanceForm(vm) } }
    vm.periodDetail?.let { PeriodDialog(vm, it) }
    if (showDrafts) AlertDialog(onDismissRequest = { showDrafts = false }, title = { Text("本机草稿") }, text = {
        LazyColumn(Modifier.heightIn(max = 400.dp)) { items(vm.savedDrafts, key = { it.s("id") }) { draft ->
            val data = draft.o("data")
            val label = when (draft.s("mode")) { "account" -> "账户 ${data.s("name")}"; "bill" -> "计划 ${data.o("terms").s("name")}"; "budget" -> "预算 ${data.s("month")} ${data.s("currency")}"; "adjust" -> "核对余额 ${data.s("target_balance")}"; else -> "${kindLabel(data.s("kind"))} ${data.s("date")} ${data.s("category")}" }
            TextButton({ showDrafts = false; vm.restoreForm(draft) }, Modifier.fillMaxWidth()) { Text(label) }
        } }
    }, confirmButton = { TextButton({ showDrafts = false }) { Text("关闭") } })
}

@Composable private fun HistoryPage(vm: FinanceViewModel, filters: () -> Unit) {
    val history = vm.history
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button({ vm.newTransaction() }, Modifier.weight(1f), enabled = !vm.busy) { Text("记一笔") }
                OutlinedButton(filters) { Text("筛选") }
                TextButton(vm::refresh, enabled = !vm.busy) { Text("刷新") }
            }
            Text("${vm.today} · 香港记账日", style = MaterialTheme.typography.bodySmall)
            if (vm.filter.length() > 0) TextButton({ vm.applyFilter(JSONObject()) }) { Text("清除当前筛选") }
        }
        if (history != null) {
            item { Text("共 ${history.optLong("total")} 笔 · 当前从 ${vm.offset + 1} 开始", style = MaterialTheme.typography.bodySmall) }
            items(history.rows("transactions"), key = { it.s("id") }) { row -> TransactionCard(vm, row) }
            item {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton({ vm.pageHistory(-25) }, enabled = vm.offset > 0 && !vm.busy) { Text("上一页") }
                    OutlinedButton({ vm.pageHistory(history.optInt("next_offset") - vm.offset) }, enabled = history.optBoolean("has_more") && !vm.busy) { Text("下一页") }
                }
            }
            item { Text("完整筛选结果的每日收支", style = MaterialTheme.typography.titleMedium) }
            items(history.rows("daily")) { day ->
                Column {
                    Text(day.s("date"), style = MaterialTheme.typography.labelLarge)
                    day.rows("currencies").forEach { code -> Text("${code.s("currency")}  收入 ${amountLabel(code, "income")}  支出 ${amountLabel(code, "expense")}", style = MaterialTheme.typography.bodySmall) }
                }
            }
            if (history.optLong("total") == 0L) item { Text("没有符合条件的流水。") }
        } else item { Text("尚无有效查询结果。刷新后显示；失败时不会沿用旧合计。") }
    }
}

@Composable private fun TransactionCard(vm: FinanceViewModel, snapshot: JSONObject) {
    val d = snapshot.o("data")
    OutlinedCard(Modifier.fillMaxWidth().testTag("finance-transaction:${snapshot.s("id")}").clickable { vm.newTransaction(snapshot) }) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text("${kindLabel(d.s("kind"))} · ${d.s("category").ifBlank { "未分类" }}", style = MaterialTheme.typography.titleMedium)
            for ((side, label) in listOf("from" to "付", "to" to "收")) d.optJSONObject(side)?.let { leg ->
                Text("$label ${vm.endpointLabel(leg.s("endpoint"))}  ${leg.s("amount")}")
            }
            Text("${d.s("date")} ${d.s("minute")}  ${d.s("note")}", style = MaterialTheme.typography.bodySmall)
            if (d.s("kind") != "adjustment") TextButton({ vm.newTransaction(snapshot, reuse = true) }, enabled = !vm.busy) { Text("再记一笔") }
        }
    }
}

@Composable private fun AccountsPage(vm: FinanceViewModel) {
    val selected = vm.selectedAccount
    BackHandler(selected != null) { vm.selectedAccount = null }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (selected != null) {
            item {
                TextButton({ vm.selectedAccount = null }) { Text("返回账户") }
                Text(selected.o("data").s("name"), style = MaterialTheme.typography.headlineSmall)
            }
            items(selected.o("data").rows("currencies"), key = { it.s("id") }) { currency ->
                val balance = vm.balances.optJSONObject(currency.s("id"))?.s("exact")
                OutlinedCard(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(currency.s("currency"), style = MaterialTheme.typography.titleMedium)
                        Text(balance?.let { runCatching { ExactMoney.readable(it) }.getOrDefault(it) } ?: if (currency.s("start_date") > vm.today) "起始日期前余额未知" else "余额暂不可用", style = MaterialTheme.typography.headlineSmall)
                        Text("起始 ${currency.s("start_date")} · 初始 ${currency.s("initial")}", style = MaterialTheme.typography.bodySmall)
                        OutlinedButton({ vm.openAdjust(null, currency.s("id")) }, enabled = balance != null && !vm.busy) { Text("核对当前余额") }
                    }
                }
            }
            item {
                Button({ vm.accountHistory(selected) }, Modifier.fillMaxWidth()) { Text("查看账户流水") }
                TextButton({ vm.newAccount(selected) }) { Text("账户设置与币种") }
            }
        } else {
            item { Button({ vm.newAccount() }, enabled = !vm.busy) { Text("添加账户") } }
            items(vm.accounts, key = { it.s("id") }) { account ->
                OutlinedCard(Modifier.fillMaxWidth().clickable { vm.openAccount(account) }) {
                    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(account.o("data").s("name"), style = MaterialTheme.typography.titleMedium)
                        account.o("data").rows("currencies").forEach { currency ->
                            val amount = vm.balances.optJSONObject(currency.s("id"))?.s("exact") ?: if (currency.s("start_date") > vm.today) "起始日前未知" else "余额暂不可用"
                            Text("${currency.s("currency")}  $amount")
                        }
                    }
                }
            }
            if (vm.accounts.isEmpty()) item { Text("先添加账户和币种，再开始记账。") }
        }
    }
}

@Composable private fun SummaryPage(vm: FinanceViewModel) {
    var month by rememberSaveable(vm.month) { mutableStateOf(vm.month) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(Modifier.weight(1f)) { FinanceField("月份 YYYY-MM", month, { month = it }) }
                Button({ vm.queryMonth(month) }, enabled = !vm.busy) { Text("查询") }
            }
        }
        vm.summary?.let { result ->
            items(result.rows("currencies"), key = { it.s("currency") }) { code ->
                OutlinedCard(Modifier.fillMaxWidth().testTag("finance-summary:${code.s("currency")}")) {
                    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                        Text(code.s("currency"), style = MaterialTheme.typography.titleLarge)
                        Text("收入 ${amountLabel(code, "income")} · 支出 ${amountLabel(code, "expense")}")
                        Text("结余 ${amountLabel(code, "net")}")
                        val budget = code.optJSONObject("budget")
                        Text(if (budget == null) "未设置预算" else "预算 ${budget.o("data").s("limit")} · 已用 ${amountLabel(code, "budget_used")} · 剩余 ${amountLabel(code, "remaining")}")
                        TextButton({ vm.newBudget(code.s("currency"), budget) }) { Text(if (budget == null) "设置预算" else "编辑预算") }
                    }
                }
            }
            item { Text("分类汇总", style = MaterialTheme.typography.titleMedium) }
            items(result.rows("categories")) { row -> Text("${row.s("currency")} · ${kindLabel(row.s("kind"))} · ${row.s("category").ifBlank { "未分类" }}  ${amountLabel(row, "amount")}") }
        }
    }
}

@Composable private fun BillsPage(vm: FinanceViewModel) {
    var planMode by rememberSaveable { mutableStateOf(false) }
    var confirmation by remember { mutableStateOf<Pair<String, () -> Unit>?>(null) }
    val state by vm.repo.state.collectAsState()
    val writable = state.connected && state.baselineReady && !state.pending && !state.offline
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(!planMode, { planMode = false }, label = { Text("账期") })
                FilterChip(planMode, { planMode = true }, label = { Text("计划") })
                Button({ vm.newBill() }, enabled = !vm.busy) { Text("新建计划") }
            }
        }
        if (planMode) {
            items(vm.plans, key = { it.s("id") }) { plan ->
                val data = plan.o("data"); val terms = data.rows("revisions").lastOrNull()?.o("terms") ?: JSONObject()
                OutlinedCard(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(terms.s("name"), style = MaterialTheme.typography.titleMedium)
                        Text("每月 ${terms.s("day")} 日 · ${kindLabel(terms.s("kind"))} · ${terms.s("currency")} ${terms.s("amount")}")
                        Text("首期 ${data.s("start_month")}" + if (data.s("ended_on").isNotBlank()) " · 已结束 ${data.s("ended_on")}" else " · 生效中")
                        Row(Modifier.horizontalScroll(rememberScrollState())) {
                            TextButton({ vm.newBill(plan) }) { Text("编辑") }
                            TextButton({ vm.queryPeriods(plan = plan.s("id")); planMode = false }) { Text("查看账期") }
                            if (data.s("ended_on").isBlank()) TextButton({ confirmation = "结束计划会停止今天之后的未处理期，既有待处理与交易保留。" to { vm.endBill(plan) } }, enabled = writable) { Text("结束") }
                            TextButton({ confirmation = "永久删除计划会取消全部未处理期；已处理记录和交易保留。" to { vm.delete(plan) } }, enabled = writable) { Text("删除") }
                        }
                    }
                }
            }
        } else {
            item {
                FinanceChoice("状态", vm.periodStatus, listOf("pending" to "待处理", "due" to "今日到期", "overdue" to "逾期", "future" to "未来", "processed" to "已处理"), { vm.queryPeriods(it) })
                if (vm.periodPlan.isNotBlank()) TextButton({ vm.queryPeriods(plan = "") }) { Text("显示全部计划") }
                Text("只读查询不会入账。确认和跳过均需明确操作。", style = MaterialTheme.typography.bodySmall)
            }
            vm.periods?.let { result ->
                items(result.rows("periods"), key = { it.s("id") }) { period ->
                    OutlinedCard(Modifier.fillMaxWidth().clickable { vm.openPeriod(period) }) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(period.o("terms").s("name"), style = MaterialTheme.typography.titleMedium)
                            Text("${period.s("due_date")} · ${periodStatusLabel(period.s("status"))}")
                            Text("计划 ${period.o("terms").s("currency")} ${period.o("terms").s("amount")}")
                            if (!period.optBoolean("default_endpoint_valid")) Text("默认账户失效，确认时请选择有效账户", color = MaterialTheme.colorScheme.error)
                        }
                    }
                }
                item {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton({ vm.queryPeriods() }, enabled = !vm.busy) { Text("第一页") }
                        OutlinedButton(vm::nextPeriods, enabled = result.optBoolean("has_more") && !vm.busy) { Text("下一页") }
                    }
                    Text("本页 ${result.rows("periods").size} 期${if (result.optBoolean("has_more")) "，还有更多" else "，已到末页"}", style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
    confirmation?.let { value -> AlertDialog(onDismissRequest = { confirmation = null }, title = { Text("确认操作") }, text = { Text(value.first) }, confirmButton = { TextButton({ confirmation = null; value.second() }) { Text("确认") } }, dismissButton = { TextButton({ confirmation = null }) { Text("取消") } }) }
}

private fun periodStatusLabel(value: String) = mapOf("due" to "今日到期", "overdue" to "逾期", "future" to "未来", "confirmed" to "已确认", "skipped" to "已跳过", "transaction_deleted" to "已确认／交易已删除")[value] ?: value

@Composable private fun PeriodDialog(vm: FinanceViewModel, period: JSONObject) {
    var skip by remember { mutableStateOf(false) }
    val state by vm.repo.state.collectAsState()
    val writable = state.connected && state.baselineReady && !state.pending && !state.offline && !vm.busy
    AlertDialog(onDismissRequest = { vm.periodDetail = null }, title = { Text(period.o("terms").s("name")) }, text = {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("${period.s("month")} · ${period.s("due_date")} · ${periodStatusLabel(period.s("status"))}")
            Text("计划金额 ${period.o("terms").s("currency")} ${period.o("terms").s("amount")}")
            period.optJSONObject("finance")?.o("data")?.o("handling")?.optJSONObject("actual")?.let { actual ->
                val leg = actual.optJSONObject("from") ?: actual.o("to")
                Text("首次实际：${leg.s("amount")} · ${actual.s("date")} ${actual.s("minute")}")
            }
            period.optJSONObject("transaction")?.let { tx ->
                Text(if (tx.optBoolean("deleted")) "关联交易已删除，账期不会重新入账。" else "当前真实交易：${(tx.o("data").optJSONObject("from") ?: tx.o("data").o("to")).s("amount")}")
                if (!tx.optBoolean("deleted")) TextButton({ vm.periodDetail = null; vm.newTransaction(tx) }) { Text("打开当前交易") }
            }
            if (period.s("status") in listOf("due", "overdue")) {
                Button({ vm.confirmPeriod(period) }, enabled = writable) { Text("核对并确认本期") }
                TextButton({ skip = true }, enabled = writable) { Text("跳过本期") }
            }
        }
    }, confirmButton = { TextButton({ vm.periodDetail = null }) { Text("关闭") } })
    if (skip) AlertDialog(onDismissRequest = { skip = false }, title = { Text("永久跳过本期？") }, text = { Text("不会产生交易，跳过后不能撤销或再次确认。") }, confirmButton = { TextButton({ skip = false; vm.skipPeriod(period) }) { Text("确认跳过") } }, dismissButton = { TextButton({ skip = false }) { Text("取消") } })
}

@Composable private fun FinanceFilters(initial: JSONObject, vm: FinanceViewModel, dismiss: () -> Unit, apply: (JSONObject) -> Unit) {
    var encoded by rememberSaveable { mutableStateOf(initial.toString()) }
    val data = JSONObject(encoded)
    fun change(key: String, value: String) { encoded = data.copyJson().apply { if (value.isBlank()) remove(key) else put(key, value) }.toString() }
    FinanceEditorFrame("流水筛选", dismiss, true, false, { apply(JSONObject(encoded)) }) {
        FinanceDate("开始日期（含当天）", data.s("start_date"), { change("start_date", it) })
        FinanceDate("结束日期（含当天）", data.s("end_date"), { change("end_date", it) })
        val types = data.s("types", "income,expense,transfer,adjustment").split(',').filter { it != "none" }.toSet()
        listOf("income", "expense", "transfer", "adjustment").forEach { kind -> FinanceToggle(kindLabel(kind), kind in types) { on ->
            val next = if (on) types + kind else types - kind
            encoded = data.copyJson().put("types", if (next.isEmpty()) "none" else next.joinToString(",")).toString()
        } }
        FinanceChoice("账户", data.s("account"), listOf("" to "全部") + vm.accounts.map { it.s("id") to it.o("data").s("name") }, { change("account", it) })
        FinanceField("精确分类（留空不限）", data.s("category"), { change("category", it) })
        FinanceToggle("只查空分类", data.has("category") && data.s("category").isEmpty()) { on -> encoded = data.copyJson().apply { if (on) put("category", "") else remove("category") }.toString() }
        FinanceField("备注包含", data.s("note"), { change("note", it) })
        FinanceChoice("金额币种", data.s("currency", "CNY"), ExactMoney.currencies.map { it to it }, { change("currency", it) })
        MoneyField("精确金额（优先；与范围二选一）", data.s("exact_amount"), { change("exact_amount", it); if (it.isNotBlank()) encoded = JSONObject(encoded).put("currency", data.s("currency", "CNY")).apply { remove("min_amount"); remove("max_amount") }.toString() })
        MoneyField("最小金额", data.s("min_amount"), { change("min_amount", it); if (it.isNotBlank()) encoded = JSONObject(encoded).put("currency", data.s("currency", "CNY")).apply { remove("exact_amount") }.toString() })
        MoneyField("最大金额", data.s("max_amount"), { change("max_amount", it); if (it.isNotBlank()) encoded = JSONObject(encoded).put("currency", data.s("currency", "CNY")).apply { remove("exact_amount") }.toString() })
        TextButton({ encoded = "{}" }) { Text("重置全部筛选") }
    }
}
