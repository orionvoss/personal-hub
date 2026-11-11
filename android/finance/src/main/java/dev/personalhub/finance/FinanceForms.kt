package dev.personalhub.finance

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONArray
import org.json.JSONObject

@Composable internal fun FinanceForm(vm: FinanceViewModel) {
    val form = vm.form ?: return
    val state by vm.repo.state.collectAsState()
    val data = form.o("data")
    val mode = form.s("mode")
    val snapshot = form.optJSONObject("snapshot")
    val writable = state.connected && state.baselineReady && !state.offline && !state.pending
    var deleteConfirm by remember { mutableStateOf(false) }
    val title = when (mode) { "account" -> "账户设置"; "transaction" -> if (snapshot == null) "记一笔" else "编辑整笔交易"; "budget" -> "月预算"; "adjust" -> "核对余额"; "bill" -> "周期计划"; "confirm" -> "核对本期实际收支"; else -> "编辑" }
    FinanceEditorFrame(title, vm::closeForm, writable, vm.busy, { vm.save() }, if (mode == "transaction" && snapshot == null) ({ vm.save(true) }) else null) {
        if (!writable) Text("当前仅保存本机草稿。完成登录和同步后，核对并明确保存。", color = MaterialTheme.colorScheme.primary)
        when (mode) {
            "account" -> AccountFields(vm, data)
            "transaction", "confirm" -> TransactionFields(vm, data, mode == "confirm")
            "budget" -> {
                FinanceField("月份 YYYY-MM", data.s("month"), { vm.change("month", it) })
                FinanceChoice("币种", data.s("currency"), ExactMoney.currencies.map { it to it }, { vm.change("currency", it) })
                MoneyField("预算上限", data.s("limit"), { vm.change("limit", it) }, true)
            }
            "adjust" -> {
                FinanceChoice("核对账户币种", data.s("endpoint"), vm.endpoints.map { it.id to it.label }, vm::changeAdjustmentEndpoint, enabled = !vm.busy)
                Text("切换账户会重读该账户版本与余额，并重置目标余额；请核对实际值后保存。", style = MaterialTheme.typography.bodySmall)
                Text("基准精确余额 ${data.s("expected_balance")}。保存实际差额，原初始金额及流水保持。")
                MoneyField("目标余额（可负）", data.s("target_balance"), { vm.change("target_balance", it) }, true)
                FinanceDate("业务日期", data.s("date"), { vm.changeTransactionDate(it) })
                FinanceTime(data.s("minute")) { vm.change("minute", it) }
                FinanceField("备注", data.s("note"), { vm.change("note", it) }, multiline = true)
            }
            "bill" -> BillFields(vm, data, snapshot != null)
        }
        Text("服务端记账参考日：${vm.today}（香港）", style = MaterialTheme.typography.bodySmall)
        vm.notice?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
        vm.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        if (snapshot != null && mode != "confirm") TextButton({ deleteConfirm = true }, enabled = writable && !vm.busy) { Text("删除", color = MaterialTheme.colorScheme.error) }
        TextButton(vm::discardForm, enabled = !state.pending && !vm.busy) { Text("丢弃本机草稿") }
    }
    if (deleteConfirm && snapshot != null) AlertDialog(onDismissRequest = { deleteConfirm = false }, title = { Text("确认删除？") }, text = { Text("删除后该 ID 不能复活；有引用的账户会被拒绝。") }, confirmButton = { TextButton({ deleteConfirm = false; vm.delete(snapshot) }) { Text("确认删除") } }, dismissButton = { TextButton({ deleteConfirm = false }) { Text("取消") } })
}

@Composable private fun AccountFields(vm: FinanceViewModel, data: JSONObject) {
    FinanceField("账户名称", data.s("name"), { vm.change("name", it) }, focus = true)
    val currencies = data.rows("currencies")
    currencies.forEachIndexed { index, row ->
        OutlinedCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                val original = vm.form?.optJSONObject("snapshot")?.o("data")?.rows("currencies")?.any { it.s("id") == row.s("id") } == true
                fun change(key: String, value: String) {
                    val rows = currencies.map { it.copyJson() }; rows[index].put(key, value); vm.change("currencies", JSONArray(rows))
                }
                FinanceChoice("币种", row.s("currency"), ExactMoney.currencies.filter { code -> currencies.none { it.s("currency") == code } || row.s("currency") == code }.map { it to it }, { change("currency", it) }, enabled = !original)
                if (original) Text("此币种端点身份永久固定", style = MaterialTheme.typography.bodySmall)
                MoneyField("初始金额", row.s("initial"), { change("initial", it) })
                FinanceDate("起始日期", row.s("start_date"), { change("start_date", it) })
                if (currencies.size > 1) TextButton({ vm.change("currencies", JSONArray(currencies.filterIndexed { i, _ -> i != index })) }) { Text("移除此币种配置") }
            }
        }
    }
    if (currencies.size < ExactMoney.currencies.size) OutlinedButton({
        val code = ExactMoney.currencies.first { c -> currencies.none { it.s("currency") == c } }
        vm.change("currencies", JSONArray(currencies + obj("id" to uuid(), "currency" to code, "initial" to "0", "start_date" to vm.today)))
    }) { Text("添加币种") }
}

@Composable private fun TransactionFields(vm: FinanceViewModel, data: JSONObject, confirming: Boolean) {
    val kind = data.s("kind")
    if (!confirming) Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        listOf("expense", "income", "transfer").forEach { next -> FilterChip(kind == next, {
            if (next != kind) vm.replaceData(data.copyJson().apply {
                put("kind", next); put("from", if (next != "income") obj("endpoint" to "", "amount" to "") else JSONObject.NULL)
                put("to", if (next != "expense") obj("endpoint" to "", "amount" to "") else JSONObject.NULL)
            })
        }, label = { Text(kindLabel(next)) }) }
    } else Text("${kindLabel(kind)} · ${vm.form!!.o("extra").o("terms").s("name")} · ${vm.form!!.o("extra").s("month")}", style = MaterialTheme.typography.titleMedium)
    val primary = if (kind == "income") "to" else "from"
    fun updateLeg(side: String, key: String, value: String) {
        vm.replaceData(data.copyJson().apply { val leg = optJSONObject(side) ?: JSONObject().also { put(side, it) }; leg.put(key, value) })
    }
    MoneyField(if (kind == "transfer") "实际付款金额" else "实际金额", data.o(primary).s("amount"), { updateLeg(primary, "amount", it) }, true)
    val restrictedCurrency = if (confirming) vm.form!!.o("extra").o("terms").s("currency") else null
    val endpoints = vm.endpoints.filter { restrictedCurrency == null || it.currency == restrictedCurrency }
    if (kind != "income") FinanceChoice(if (kind == "transfer") "付款账户币种" else "账户币种", data.o("from").s("endpoint"), endpoints.map { it.id to it.label }, { vm.chooseEndpoint("from", it) })
    if (kind != "expense") FinanceChoice(if (kind == "transfer") "收款账户币种" else "账户币种", data.o("to").s("endpoint"), endpoints.map { it.id to it.label }, { vm.chooseEndpoint("to", it) })
    if (kind == "transfer") {
        val from = vm.endpoint(data.o("from").s("endpoint")); val to = vm.endpoint(data.o("to").s("endpoint"))
        if (from != null && to != null && from.currency == to.currency) Text("同币种转账使用相同实际金额；整笔保存。")
        else MoneyField("实际收款金额", data.o("to").s("amount"), { updateLeg("to", "amount", it) })
    }
    FinanceField("分类", data.s("category"), { vm.change("category", it) })
    FinanceDate("业务日期", data.s("date"), { vm.changeTransactionDate(it) })
    var more by remember(vm.form?.s("id")) { mutableStateOf(vm.form?.optJSONObject("snapshot") != null || confirming) }
    TextButton({ more = !more }) { Text(if (more) "收起其他字段" else "时间、备注与预算") }
    if (more) {
        FinanceTime(data.s("minute")) { vm.change("minute", it) }
        FinanceField("备注", data.s("note"), { vm.change("note", it) }, multiline = true)
        if (kind != "transfer") FinanceToggle("计入预算", data.optBoolean("included_in_budget", true)) { vm.change("included_in_budget", it) }
    }
    if (kind == "transfer") Text("转账不计收入、支出或预算。两个币种保持各自实际金额。", style = MaterialTheme.typography.bodySmall)
}

@Composable private fun BillFields(vm: FinanceViewModel, data: JSONObject, editing: Boolean) {
    val terms = data.o("terms")
    fun change(key: String, value: Any?) { vm.change("terms", terms.copyJson().put(key, value ?: JSONObject.NULL)) }
    FinanceField("计划名称", terms.s("name"), { change("name", it) }, focus = true)
    FinanceField("首期月份 YYYY-MM", data.s("start_month"), { vm.change("start_month", it) }, enabled = !editing)
    FinanceField("每月到期日 1–31", terms.s("day"), { change("day", it.toIntOrNull() ?: it) }, number = true)
    FinanceChoice("类型", terms.s("kind"), listOf("expense" to "支出", "income" to "收入"), { change("kind", it) })
    FinanceChoice("币种", terms.s("currency"), ExactMoney.currencies.map { it to it }, { vm.change("terms", terms.copyJson().put("currency", it).put("endpoint", "")) })
    FinanceChoice("默认账户", terms.s("endpoint"), vm.endpoints.filter { it.currency == terms.s("currency") }.map { it.id to it.label }, { change("endpoint", it) })
    MoneyField("计划金额", terms.s("amount"), { change("amount", it) })
    FinanceField("分类", terms.s("category"), { change("category", it) })
    FinanceField("备注", terms.s("note"), { change("note", it) }, multiline = true)
    FinanceToggle("计入预算", terms.optBoolean("included_in_budget", true)) { change("included_in_budget", it) }
    FinanceDate("结束日期（可留空）", data.s("end_date"), { vm.change("end_date", it.ifBlank { null }) })
    Text(if (editing) "编辑从下一自然月（或尚未开始的首期）生效；过去和本月原期保持。立即停止请使用结束计划。" else "到期只提示待处理，每次实际入账都需要明确确认。", style = MaterialTheme.typography.bodySmall)
}
