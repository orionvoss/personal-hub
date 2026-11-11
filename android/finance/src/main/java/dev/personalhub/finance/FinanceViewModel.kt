package dev.personalhub.finance

import androidx.compose.runtime.*
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import dev.personalhub.shared.HubRepository
import kotlinx.coroutines.launch
import kotlinx.coroutines.Job
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONArray
import org.json.JSONObject
import java.net.URLEncoder
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId
import java.time.ZonedDateTime
import java.util.UUID

internal fun obj(vararg fields: Pair<String, Any?>) = JSONObject().apply { fields.forEach { put(it.first, it.second ?: JSONObject.NULL) } }
internal fun JSONObject.s(key: String, fallback: String = "") = if (isNull(key)) fallback else optString(key, fallback)
internal fun JSONObject.o(key: String) = optJSONObject(key) ?: JSONObject()
internal fun JSONObject.rows(key: String) = (optJSONArray(key) ?: JSONArray()).let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }
internal fun JSONObject.copyJson() = JSONObject(toString())
internal fun enc(value: String) = URLEncoder.encode(value, "UTF-8")
internal fun uuid() = UUID.randomUUID().toString()
internal fun hkToday() = LocalDate.now(ZoneId.of("Asia/Hong_Kong")).toString()
internal fun hkMinute() = ZonedDateTime.now(ZoneId.of("Asia/Hong_Kong")).toLocalTime().toString().take(5)
internal fun kindLabel(kind: String) = mapOf("income" to "收入", "expense" to "支出", "transfer" to "转账", "adjustment" to "余额调整")[kind] ?: kind

internal data class Endpoint(val id: String, val currency: String, val start: String, val account: JSONObject) {
    val label get() = account.o("data").s("name") + " · " + currency
    val accountVersion get() = account.getLong("version")
}

internal class FinanceViewModel(val repo: HubRepository) : ViewModel() {
    var tab by mutableIntStateOf(0)
    var entries by mutableStateOf<List<JSONObject>>(emptyList())
    var accounts by mutableStateOf<List<JSONObject>>(emptyList())
    var balances by mutableStateOf(JSONObject())
    var reference by mutableStateOf(JSONObject())
    var history by mutableStateOf<JSONObject?>(null)
    var summary by mutableStateOf<JSONObject?>(null)
    var periods by mutableStateOf<JSONObject?>(null)
    var plans by mutableStateOf<List<JSONObject>>(emptyList())
    var periodDetail by mutableStateOf<JSONObject?>(null)
    var selectedAccount by mutableStateOf<JSONObject?>(null)
    var form by mutableStateOf<JSONObject?>(null)
    var restorable by mutableStateOf<JSONObject?>(null)
    var savedDrafts by mutableStateOf<List<JSONObject>>(emptyList())
    private var draftPool = JSONObject()
    private var draftsLoaded = false
    var error by mutableStateOf<String?>(null)
    var notice by mutableStateOf<String?>(null)
    var busy by mutableStateOf(false)
    var filter by mutableStateOf(JSONObject())
    var offset by mutableIntStateOf(0)
    var month by mutableStateOf(YearMonth.now(ZoneId.of("Asia/Hong_Kong")).toString())
    var periodStatus by mutableStateOf("pending")
    var periodPlan by mutableStateOf("")
    private var historySequence: Long? = null
    private var contextId = repo.state.value.contextId
    private var work: Job? = null
    private var workSerial = 0L
    private var refreshAfterWork = false
    private val draftMutex = Mutex()
    private var draftSerial = 0L
    private val draftKey = "finance.editor.v1"
    val today get() = reference.s("today", hkToday())
    val endpoints get() = accounts.flatMap { a -> a.o("data").rows("currencies").map { Endpoint(it.s("id"), it.s("currency"), it.s("start_date"), a) } }
    fun endpoint(id: String) = endpoints.firstOrNull { it.id == id }
    fun endpointLabel(id: String) = endpoint(id)?.label ?: "账户币种已不可用"
    fun run(block: suspend () -> Unit) {
        if (busy) return
        val serial = ++workSerial; busy = true; error = null
        work = viewModelScope.launch {
            try { block() } catch (e: CancellationException) { throw e }
            catch (e: Exception) { if (serial == workSerial) error = e.message ?: "操作失败，请保留输入后重试" }
            finally { if (serial == workSerial) { busy = false; if (refreshAfterWork) { refreshAfterWork = false; refresh() } } }
        }
    }
    fun contextChanged(next: String) {
        if (contextId == next) return
        workSerial++; work?.cancel(); contextId = next; busy = false; refreshAfterWork = false; entries = emptyList(); accounts = emptyList(); plans = emptyList()
        balances = JSONObject(); reference = JSONObject(); history = null; summary = null; periods = null
        periodDetail = null; selectedAccount = null; form = null; restorable = null; historySequence = null; savedDrafts = emptyList(); draftPool = JSONObject(); draftsLoaded = false
        error = null; notice = "接入上下文已改变，旧草稿保留在原上下文中"
    }
    fun refresh() { if (busy) refreshAfterWork = true else run { refreshData() } }
    private suspend fun refreshData() {
        entries = repo.snapshots("finance").filterNot { it.optBoolean("deleted") }
        accounts = entries.filter { it.s("kind") == "account" }
        plans = entries.filter { it.s("kind") == "bill_plan" }
        // Durable local work is loaded before any network/cache lookup can fail.
        if (!draftsLoaded) draftMutex.withLock {
            val stored = repo.draft(draftKey) ?: JSONObject()
            draftPool = if (stored.has("mode")) JSONObject().put(stored.s("id"), stored) else stored
            updateDrafts(); draftsLoaded = true
        }
        when (tab) { 0 -> history = null; 2 -> summary = null; 3 -> periods = null }
        try { loadAccounts() } catch (e: Exception) { if (!repo.state.value.offline) throw e }
        when (tab) { 0 -> loadHistory(0); 2 -> loadSummary(); 3 -> loadPeriods(false) }
        selectedAccount?.let { old -> selectedAccount = accounts.firstOrNull { it.s("id") == old.s("id") } }
    }
    private suspend fun loadAccounts() {
        balances = JSONObject()
        try {
        val collected = mutableListOf<JSONObject>()
        val newBalances = JSONObject()
        var after = ""
        var sequence: Long? = null
        var pages = 0
        do {
            val response = repo.get("/finance/accounts?limit=100" + if (after.isBlank()) "" else "&after=${enc(after)}")
            val stamp = response.getLong("reference_sequence")
            require(sequence == null || sequence == stamp) { "账户清单已变化，请刷新后重读完整清单" }
            sequence = stamp
            collected += response.rows("accounts")
            response.o("balances").let { values -> values.keys().forEach { newBalances.put(it, values.get(it)) } }
            reference = response.o("reference")
            after = response.s("next_after")
            pages++
            require(pages <= 100) { "账户超过 10000 项，请缩小使用范围" }
            if (response.optBoolean("has_more")) require(after.isNotBlank()) { "账户页游标无效" }
        } while (response.optBoolean("has_more"))
        accounts = collected; balances = newBalances
        } catch (e: Exception) { balances = JSONObject(); throw e }
    }
    fun chooseTab(index: Int) { tab = index; refresh() }
    fun applyFilter(next: JSONObject) { filter = next.copyJson(); historySequence = null; history = null; offset = 0; refresh() }
    fun pageHistory(delta: Int) = run { loadHistory((offset + delta).coerceAtLeast(0)) }
    private suspend fun loadHistory(nextOffset: Int) {
        val parameters = mutableListOf("limit=25", "offset=$nextOffset")
        filter.keys().forEach { key -> parameters += enc(key) + "=" + enc(filter.s(key)) }
        if (nextOffset > 0) parameters += "at_sequence=" + requireNotNull(historySequence) { "请先刷新第一页" }
        try {
            val response = repo.get("/finance/transactions?" + parameters.joinToString("&"))
            historySequence = response.getLong("reference_sequence")
            reference = response.o("reference"); history = response; offset = nextOffset
        } catch (e: Exception) { history = null; historySequence = null; offset = 0; throw e }
    }
    fun queryMonth(value: String) { month = value; summary = null; refresh() }
    private suspend fun loadSummary() {
        summary = null; YearMonth.parse(month)
        try { summary = repo.get("/finance/month?month=${enc(month)}"); reference = summary!!.o("reference") }
        catch (e: Exception) { summary = null; throw e }
    }
    fun queryPeriods(status: String = periodStatus, plan: String = periodPlan) { periodStatus = status; periodPlan = plan; periods = null; refresh() }
    fun nextPeriods() = run { loadPeriods(true) }
    private suspend fun loadPeriods(next: Boolean) {
        var path = "/finance/bill-periods?limit=25&status=$periodStatus"
        if (periodPlan.isNotBlank()) path += "&plan_id=${enc(periodPlan)}"
        if (next) {
            val old = requireNotNull(periods)
            val cursor = old.o("next")
            path += "&after_date=${enc(cursor.s("after_date"))}&after_id=${enc(cursor.s("after_id"))}&at_sequence=${old.getLong("reference_sequence")}&at_today=${old.o("reference").s("today")}"
        }
        try { periods = repo.get(path); reference = periods!!.o("reference") }
        catch (e: Exception) { periods = null; throw e }
    }
    fun openPeriod(row: JSONObject) = run {
        val r = repo.get("/finance/bills/${enc(row.s("plan_id"))}/periods/${enc(row.s("month"))}")
        reference = r.o("reference"); periodDetail = r.o("period")
    }
    fun openAccount(row: JSONObject) { selectedAccount = row; tab = 1 }
    fun accountHistory(row: JSONObject) { selectedAccount = null; tab = 0; applyFilter(obj("account" to row.s("id"))) }
    fun begin(mode: String, data: JSONObject, snapshot: JSONObject? = null, id: String = snapshot?.s("id") ?: uuid(), extra: JSONObject? = null) {
        form = draftPool.optJSONObject(id)?.copyJson() ?: obj("mode" to mode, "id" to id, "snapshot" to snapshot, "data" to data, "extra" to extra, "context_id" to contextId)
        error = null; if (snapshot == null || draftPool.has(id)) persistForm()
    }
    fun change(key: String, value: Any?) {
        if (busy) return
        form = form?.copyJson()?.apply { o("data").put(key, value ?: JSONObject.NULL) }
        persistForm()
    }
    fun replaceData(value: JSONObject) { if (busy) return; form = form?.copyJson()?.apply { put("data", value) }; persistForm() }
    fun chooseEndpoint(side: String, id: String) {
        if (busy) return
        form = form?.copyJson()?.apply {
            val data = o("data"); val leg = data.optJSONObject(side) ?: JSONObject().also { data.put(side, it) }
            leg.put("endpoint", id); o("extra").o("automatic").remove(side)
        }
        persistForm()
    }
    fun changeTransactionDate(date: String) {
        if (busy) return
        form = form?.copyJson()?.apply {
            val data = o("data").put("date", date); val automatic = o("extra").o("automatic")
            for (side in listOf("from", "to")) {
                val remembered = automatic.s(side)
                if (remembered.isBlank() || data.o(side).s("endpoint") != remembered) continue
                val ep = endpoint(remembered)
                val valid = runCatching { LocalDate.parse(date); ep != null && date <= today && ep.start <= date }.getOrDefault(false)
                if (!valid) { data.o(side).put("endpoint", ""); automatic.remove(side) }
            }
        }
        persistForm()
    }
    private fun persistForm() {
        val frozen = form?.copyJson() ?: return
        val serial = ++draftSerial
        notice = "正在保存草稿…"
        viewModelScope.launch {
            draftMutex.withLock {
                try {
                    val updated = draftPool.copyJson().put(frozen.s("id"), frozen)
                    repo.saveDraft(draftKey, updated, frozen.s("context_id"))
                    if (frozen.s("context_id") != contextId) return@withLock
                    draftPool = updated; updateDrafts(); restorable = frozen
                    if (serial == draftSerial) notice = "已保存到本机，尚未提交"
                }
                catch (e: Exception) { error = "草稿保存失败：${e.message}" }
            }
        }
    }
    fun closeForm() { form = null; notice = "草稿已保留，可继续编辑" }
    private fun updateDrafts() { savedDrafts = draftPool.keys().asSequence().mapNotNull { draftPool.optJSONObject(it) }.toList(); restorable = savedDrafts.lastOrNull() }
    fun restoreForm(row: JSONObject? = restorable) { form = row?.copyJson(); error = null }
    private suspend fun removeDraft(id: String, expectedContext: String) {
        draftMutex.withLock {
            val updated = draftPool.copyJson().apply { remove(id) }
            repo.saveDraft(draftKey, updated, expectedContext); draftPool = updated; updateDrafts()
        }
    }
    fun discardForm() = run { form?.let { removeDraft(it.s("id"), it.s("context_id")) }; form = null; notice = "已丢弃这份本机草稿" }
    fun newAccount(snapshot: JSONObject? = null) {
        begin("account", snapshot?.o("data")?.copyJson() ?: obj("type" to "account", "name" to "", "currencies" to JSONArray().put(obj("id" to uuid(), "currency" to "CNY", "initial" to "0", "start_date" to today))), snapshot)
    }
    fun newTransaction(snapshot: JSONObject? = null, reuse: Boolean = false, kind: String = "expense") = run {
        try { loadAccounts() } catch (e: Exception) {
            // A complete module replica can prepare a local draft without a list-cache hit.
            // Never guess a current server date or permit a network mutation while offline.
            if (!repo.state.value.offline) throw e
        }
        if (snapshot?.o("data")?.s("kind") == "adjustment") { openAdjustData(snapshot, (snapshot.o("data").optJSONObject("from") ?: snapshot.o("data").o("to")).s("endpoint")); return@run }
        if (snapshot != null && !reuse) { begin("transaction", snapshot.o("data").copyJson(), snapshot); return@run }
        val source = snapshot?.o("data")
        val selectedKind = source?.s("kind") ?: kind
        val pref = repo.preference("finance.endpoints.$selectedKind")?.let { runCatching { JSONObject(it) }.getOrNull() }
        val freshDate = if (repo.state.value.offline && reference.s("today") != hkToday()) "" else today
        fun leg(side: String): Any? {
            if (selectedKind == "income" && side == "from" || selectedKind == "expense" && side == "to") return null
            val saved = source?.o(side) ?: pref?.o(side)
            val e = saved?.let { endpoint(it.s("endpoint")) }
            val valid = e != null && freshDate.isNotBlank() && e.start <= freshDate && (source != null || e.currency == saved.s("currency"))
            return obj("endpoint" to if (valid) e!!.id else "", "amount" to "")
        }
        val prepared = obj("type" to "transaction", "kind" to selectedKind, "date" to freshDate, "minute" to hkMinute(), "from" to leg("from"), "to" to leg("to"), "category" to (source?.s("category") ?: ""), "note" to "", "included_in_budget" to (source?.optBoolean("included_in_budget", true) ?: true))
        begin("transaction", prepared, extra = obj("automatic" to obj("from" to prepared.o("from").s("endpoint"), "to" to prepared.o("to").s("endpoint"))))
    }
    fun openAdjust(snapshot: JSONObject?, endpointId: String) = run { openAdjustData(snapshot, endpointId) }
    private suspend fun openAdjustData(snapshot: JSONObject?, endpointId: String) {
        val ep = requireNotNull(endpoint(endpointId)) { "账户币种已不可用" }
        val current = repo.get("/finance/entries/${enc(ep.account.s("id"))}")
        val amount = current.o("balances").optJSONObject(endpointId)?.s("exact") ?: error("起始日前余额未知，不能核对")
        begin("adjust", obj("endpoint" to endpointId, "account_version" to current.o("finance").getLong("version"), "expected_balance" to amount, "target_balance" to amount, "date" to (snapshot?.o("data")?.s("date") ?: today), "minute" to (snapshot?.o("data")?.s("minute") ?: hkMinute()), "note" to (snapshot?.o("data")?.s("note") ?: "")), snapshot)
    }
    fun changeAdjustmentEndpoint(id: String) = run {
        val original = requireNotNull(form).copyJson()
        require(original.s("mode") == "adjust")
        val ep = requireNotNull(endpoint(id)) { "账户币种已不可用" }
        val current = repo.get("/finance/entries/${enc(ep.account.s("id"))}")
        val amount = current.o("balances").optJSONObject(id)?.s("exact") ?: error("起始日前余额未知，不能核对")
        require(original.s("context_id") == contextId) { "接入上下文已改变" }
        if (form?.s("id") == original.s("id")) {
            form = original.apply { o("data").put("endpoint", id).put("account_version", current.o("finance").getLong("version"))
                .put("expected_balance", amount).put("target_balance", amount) }
            persistForm()
        }
    }
    fun newBudget(currency: String, snapshot: JSONObject? = null) = begin("budget", snapshot?.o("data")?.copyJson() ?: obj("type" to "budget", "month" to month, "currency" to currency, "limit" to ""), snapshot)
    fun newBill(snapshot: JSONObject? = null) {
        val data = snapshot?.o("data")
        val revision = data?.rows("revisions")?.lastOrNull()
        begin("bill", obj("start_month" to (data?.s("start_month") ?: month), "end_date" to revision?.opt("end_date"), "terms" to (revision?.o("terms")?.copyJson() ?: obj("name" to "", "day" to 1, "kind" to "expense", "currency" to "CNY", "endpoint" to "", "amount" to "", "category" to "", "note" to "", "included_in_budget" to true))), snapshot)
    }
    fun confirmPeriod(row: JSONObject) = run {
        loadAccounts()
        val latest = repo.get("/finance/bills/${enc(row.s("plan_id"))}/periods/${enc(row.s("month"))}")
        val period = latest.o("period"); reference = latest.o("reference")
        require(period.s("status") in listOf("due", "overdue")) { "只有到期／逾期账期可以确认" }
        val terms = period.o("terms")
        val ep = endpoint(terms.s("endpoint"))?.takeIf { it.currency == terms.s("currency") && it.start <= today }
        val leg = obj("endpoint" to (ep?.id ?: ""), "amount" to terms.s("amount"))
        val tx = obj("kind" to terms.s("kind"), "date" to today, "minute" to "12:00", "from" to if (terms.s("kind") == "expense") leg else null, "to" to if (terms.s("kind") == "income") leg else null, "category" to terms.s("category"), "note" to terms.s("note"), "included_in_budget" to terms.optBoolean("included_in_budget", true))
        begin("confirm", tx, id = period.s("id"), extra = period)
        periodDetail = null
    }
    fun delete(snapshot: JSONObject) = run { submit(snapshot.s("id"), snapshot.getLong("version"), obj("type" to "delete")); selectedAccount = null; form = null; refreshData() }
    fun endBill(snapshot: JSONObject) = run { submit(snapshot.s("id"), snapshot.getLong("version"), obj("type" to "end_bill")); refreshData() }
    fun skipPeriod(period: JSONObject) = run {
        submit(period.s("id"), 0, obj("type" to "skip_bill", "plan_id" to period.s("plan_id"), "plan_version" to period.getLong("plan_version"), "month" to period.s("month")))
        periodDetail = null; refreshData()
    }
    private suspend fun submit(id: String, version: Long, operation: JSONObject, expectedContext: String = contextId) = repo.command("/finance/commands", "POST", obj("request_id" to uuid(), "id" to id, "base_version" to version, "operation" to operation), expectedContext)
    fun save(again: Boolean = false) = run {
        val f = requireNotNull(form).copyJson()
        val data = f.o("data")
        val snapshot = f.optJSONObject("snapshot")
        val operation = when (f.s("mode")) {
            "account" -> {
                require(data.s("name").isNotBlank()) { "请输入账户名称" }
                val currencies = data.rows("currencies")
                require(currencies.size in 1..8 && currencies.map { it.s("currency") }.distinct().size == currencies.size) { "每个账户需有 1–8 种不同币种" }
                currencies.forEach { LocalDate.parse(it.s("start_date")); it.put("initial", ExactMoney.canonical(it.s("initial"))) }
                data.put("currencies", JSONArray(currencies)); obj("type" to "put", "data" to data)
            }
            "transaction" -> obj("type" to "put", "data" to normalizedTransaction(data))
            "budget" -> { YearMonth.parse(data.s("month")); data.put("limit", ExactMoney.positive(data.s("limit"))); obj("type" to "put", "data" to data) }
            "adjust" -> { validateBusinessDate(data.s("date")); data.put("target_balance", ExactMoney.canonical(data.s("target_balance"))); data.put("type", "adjust"); data }
            "bill" -> {
                val terms = data.o("terms")
                require(terms.s("name").isNotBlank()) { "请输入计划名称" }
                require(terms.getInt("day") in 1..31) { "到期日应为 1–31" }
                terms.put("amount", ExactMoney.positive(terms.s("amount")))
                require(endpoint(terms.s("endpoint"))?.currency == terms.s("currency")) { "请选择同币种有效账户" }
                val op = obj("type" to if (snapshot == null) "create_bill" else "edit_bill", "terms" to terms, "end_date" to data.s("end_date").ifBlank { null })
                if (snapshot == null) { YearMonth.parse(data.s("start_month")); op.put("start_month", data.s("start_month")) }
                op
            }
            "confirm" -> {
                val p = f.o("extra"); val tx = normalizedTransaction(data).apply { remove("type") }
                val ep = requireNotNull(endpoint((tx.optJSONObject("from") ?: tx.o("to")).s("endpoint")))
                require(ep.currency == p.o("terms").s("currency")) { "确认账期不能改变计划币种" }
                obj("type" to "confirm_bill", "plan_id" to p.s("plan_id"), "plan_version" to p.getLong("plan_version"), "month" to p.s("month"), "account_version" to ep.accountVersion, "transaction" to tx)
            }
            else -> error("未知表单")
        }
        submit(f.s("id"), snapshot?.getLong("version") ?: 0, operation, f.s("context_id"))
        require(f.s("context_id") == repo.state.value.contextId) { "接入上下文已改变，原草稿留在原上下文供核对" }
        if (f.s("mode") == "transaction") {
            val pref = JSONObject()
            for (side in listOf("from", "to")) data.optJSONObject(side)?.let { leg -> endpoint(leg.s("endpoint"))?.let { pref.put(side, obj("endpoint" to it.id, "currency" to it.currency)) } }
            repo.setPreference("finance.endpoints.${data.s("kind")}", pref.toString())
        }
        removeDraft(f.s("id"), f.s("context_id")); if (form?.s("id") == f.s("id")) form = null
        notice = "已保存到服务器"; refreshData()
        if (again && f.s("mode") == "transaction") {
            val next = data.copyJson().apply { put("date", today); put("minute", hkMinute()); put("note", ""); optJSONObject("from")?.put("amount", ""); optJSONObject("to")?.put("amount", "") }
            begin("transaction", next, extra = obj("automatic" to obj("from" to next.o("from").s("endpoint"), "to" to next.o("to").s("endpoint"))))
        }
    }
    private fun validateBusinessDate(value: String) { LocalDate.parse(value); require(value <= today) { "业务日期不能晚于服务端参考日期 $today" } }
    private fun normalizedTransaction(original: JSONObject): JSONObject {
        val data = original.copyJson(); validateBusinessDate(data.s("date"))
        require(Regex("([01][0-9]|2[0-3]):[0-5][0-9]").matches(data.s("minute"))) { "时间格式为 HH:mm" }
        val kind = data.s("kind")
        require(kind in listOf("income", "expense", "transfer")) { "余额调整必须使用专用入口" }
        if (kind == "income") data.put("from", JSONObject.NULL)
        if (kind == "expense") data.put("to", JSONObject.NULL)
        // Same-currency transfer has one editable amount; fill the other leg before validating it.
        if (kind == "transfer" && endpoint(data.o("from").s("endpoint"))?.currency == endpoint(data.o("to").s("endpoint"))?.currency) {
            data.o("to").put("amount", data.o("from").s("amount"))
        }
        for (side in listOf("from", "to")) data.optJSONObject(side)?.let { leg ->
            val ep = requireNotNull(endpoint(leg.s("endpoint"))) { "请选择有效账户币种" }
            require(ep.start <= data.s("date")) { "交易日期早于账户开账日期" }
            leg.put("amount", ExactMoney.positive(leg.s("amount")))
        }
        if (kind == "transfer") {
            require(data.o("from").s("endpoint") != data.o("to").s("endpoint")) { "转账两端不能相同" }
            if (endpoint(data.o("from").s("endpoint"))?.currency == endpoint(data.o("to").s("endpoint"))?.currency) {
                data.o("to").put("amount", data.o("from").s("amount"))
            }
        }
        return data
    }
    companion object {
        fun factory(repo: HubRepository) = object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST") override fun <T : ViewModel> create(modelClass: Class<T>): T = FinanceViewModel(repo) as T
        }
    }
}
