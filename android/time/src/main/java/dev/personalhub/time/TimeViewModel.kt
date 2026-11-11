package dev.personalhub.time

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
import java.time.*
import java.util.UUID

internal fun obj(vararg fields: Pair<String, Any?>) = JSONObject().apply { fields.forEach { put(it.first, it.second ?: JSONObject.NULL) } }
internal fun JSONObject.s(key: String, fallback: String = "") = if (isNull(key)) fallback else optString(key, fallback)
internal fun JSONObject.o(key: String) = optJSONObject(key) ?: JSONObject()
internal fun JSONObject.rows(key: String) = (optJSONArray(key) ?: JSONArray()).let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } }
internal fun JSONObject.strings(key: String) = (optJSONArray(key) ?: JSONArray()).let { a -> (0 until a.length()).map { a.getString(it) } }
internal fun JSONObject.copyJson() = JSONObject(toString())
internal fun enc(value: String) = URLEncoder.encode(value, "UTF-8")
internal fun uuid() = UUID.randomUUID().toString()
internal fun emptyRule() = obj("frequency" to "daily", "interval" to 1, "weekdays" to JSONArray(), "ending" to obj("type" to "never"))

internal class TimeViewModel(val repo: HubRepository) : ViewModel() {
    var tab by mutableIntStateOf(0)
    var todos by mutableStateOf<List<JSONObject>>(emptyList())
    var projects by mutableStateOf<List<JSONObject>>(emptyList())
    var eventSeries by mutableStateOf<List<JSONObject>>(emptyList())
    var todoSeries by mutableStateOf<List<JSONObject>>(emptyList())
    var todoList by mutableStateOf<JSONObject?>(null)
    var calendar by mutableStateOf<JSONObject?>(null)
    var exceptions by mutableStateOf<JSONObject?>(null)
    var seriesAction by mutableStateOf<JSONObject?>(null)
    var selectedProject by mutableStateOf("")
    var zone by mutableStateOf("Asia/Hong_Kong")
    var calendarView by mutableStateOf("month")
    var anchor by mutableStateOf(LocalDate.now(ZoneId.of("Asia/Hong_Kong")))
    var selectedDate by mutableStateOf(anchor)
    var status by mutableStateOf("incomplete")
    var due by mutableStateOf("all")
    var planFilter by mutableStateOf("all")
    var categories by mutableStateOf("events,todo_plans,todo_deadlines")
    var occurrenceStart by mutableStateOf(anchor.toString())
    var occurrenceEnd by mutableStateOf(anchor.plusDays(31).toString())
    var form by mutableStateOf<JSONObject?>(null)
    var drafts by mutableStateOf<List<JSONObject>>(emptyList())
    var busy by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)
    var notice by mutableStateOf<String?>(null)
    private val draftMutex = Mutex()
    private var draftPool = JSONObject()
    private val draftKey = "time.editors.v1"
    private var preferencesLoaded = false
    private var contextId = repo.state.value.contextId
    private var work: Job? = null
    private var workSerial = 0L
    private var refreshAfterWork = false
    private var filterPreferenceDirty = false
    private var draftSerial = 0L
    private var lastToday = LocalDate.now(ZoneId.of(zone))
    val today get() = LocalDate.now(ZoneId.of(zone))
    val project get() = projects.firstOrNull { it.s("id") == selectedProject }
    fun run(block: suspend () -> Unit) {
        if (busy) return
        val serial = ++workSerial; busy = true; error = null
        work = viewModelScope.launch {
            try { block() } catch (e: CancellationException) { throw e }
            catch (e: Exception) { if (serial == workSerial) error = e.message ?: "操作失败，输入已保留" }
            finally { if (serial == workSerial) { busy = false; if (refreshAfterWork) { refreshAfterWork = false; refresh() } } }
        }
    }
    fun contextChanged(next: String) {
        if (next == contextId) return
        workSerial++; work?.cancel(); contextId = next; busy = false; refreshAfterWork = false; filterPreferenceDirty = false; preferencesLoaded = false
        form = null; drafts = emptyList(); draftPool = JSONObject(); todos = emptyList(); projects = emptyList()
        eventSeries = emptyList(); todoSeries = emptyList(); todoList = null; calendar = null; exceptions = null; seriesAction = null
        selectedProject = ""; error = null; notice = "接入上下文已改变，旧草稿保留在原上下文中"
    }
    fun refresh() { if (busy) refreshAfterWork = true else run { refreshData() } }
    private suspend fun refreshData() {
        todos = repo.snapshots("todo").filterNot { it.optBoolean("deleted") }
        projects = repo.snapshots("project").filterNot { it.optBoolean("deleted") }
        eventSeries = repo.snapshots("series").filterNot { it.optBoolean("deleted") }
        todoSeries = repo.snapshots("todo_series").filterNot { it.optBoolean("deleted") }
        if (!preferencesLoaded) {
            zone = repo.preference("time.zone")?.takeIf { runCatching { ZoneId.of(it) }.isSuccess } ?: zone
            calendarView = repo.preference("time.calendar-view")?.takeIf { it in listOf("month", "week") } ?: "month"
            status = repo.preference("time.status")?.takeIf { it in listOf("all", "incomplete", "completed", "skipped") } ?: status
            due = repo.preference("time.due")?.takeIf { it in listOf("all", "today", "overdue", "future", "none") } ?: due
            planFilter = repo.preference("time.plan")?.takeIf { it in listOf("all", "today", "none") } ?: planFilter
            selectedProject = repo.preference("time.project") ?: ""
            categories = repo.preference("time.categories") ?: categories
            anchor = today; selectedDate = today; lastToday = today; occurrenceStart = today.toString(); occurrenceEnd = today.plusDays(31).toString()
            draftMutex.withLock { draftPool = repo.draft(draftKey) ?: JSONObject(); updateDraftList() }
            preferencesLoaded = true
        }
        if (selectedProject.isNotBlank() && projects.none { it.s("id") == selectedProject }) { selectedProject = ""; repo.setPreference("time.project", "") }
        if (filterPreferenceDirty) {
            repo.setPreference("time.status", status); repo.setPreference("time.due", due); repo.setPreference("time.plan", planFilter); filterPreferenceDirty = false
        }
        if (tab == 0) loadTodos()
        if (tab == 1) loadCalendar()
    }
    fun onResume() {
        val current = today
        if (current != lastToday) {
            if (anchor == lastToday) anchor = current
            if (selectedDate == lastToday) selectedDate = current
            if (occurrenceStart == lastToday.toString() && occurrenceEnd == lastToday.plusDays(31).toString()) { occurrenceStart = current.toString(); occurrenceEnd = current.plusDays(31).toString() }
            lastToday = current; refresh()
        }
    }
    fun chooseTab(value: Int) { tab = value; refresh() }
    fun setFilters(nextStatus: String = status, nextDue: String = due, nextPlan: String = planFilter) {
        status = nextStatus; due = nextDue; planFilter = nextPlan
        filterPreferenceDirty = true; todoList = null; refresh()
    }
    private suspend fun loadTodos() {
        todoList = null
        val start = occurrenceStart; val end = occurrenceEnd
        val days = java.time.temporal.ChronoUnit.DAYS.between(TimeRules.date(start), TimeRules.date(end))
        require(days in 1..366) { "重复预览范围须为 1–366 天，结束日不包含" }
        try { todoList = repo.get("/todos?status=$status&due=$due&plan=$planFilter&time_zone=${enc(zone)}&include_recurring=true&start_date=$start&end_date=$end") }
        catch (e: Exception) { todoList = null; throw e }
    }
    fun selectProject(id: String) { selectedProject = id; viewModelScope.launch { repo.setPreference("time.project", id) } }
    fun setCalendar(view: String = calendarView, timeZone: String = zone, category: String = categories) {
        run {
            ZoneId.of(timeZone); calendarView = view; zone = timeZone; categories = category
            repo.setPreference("time.calendar-view", view); repo.setPreference("time.zone", timeZone); repo.setPreference("time.categories", category)
            loadCalendar()
        }
    }
    fun selectCalendarDate(date: LocalDate) { selectedDate = date; if (calendarView == "month" && java.time.YearMonth.from(date) != java.time.YearMonth.from(anchor)) { anchor = date; refresh() } }
    fun moveCalendar(amount: Long) { anchor = if (calendarView == "week") anchor.plusWeeks(amount) else anchor.plusMonths(amount); selectedDate = anchor; refresh() }
    fun calendarToday() { anchor = today; selectedDate = today; refresh() }
    private suspend fun loadCalendar() {
        calendar = null
        val start = if (calendarView == "week") anchor.minusDays(anchor.dayOfWeek.value.toLong() - 1) else anchor.withDayOfMonth(1)
        val end = if (calendarView == "week") start.plusWeeks(1) else start.plusMonths(1)
        try { calendar = repo.get("/events?start_date=$start&end_date=$end&time_zone=${enc(zone)}&categories=${enc(categories)}") }
        catch (e: Exception) { calendar = null; throw e }
    }
    fun begin(mode: String, data: JSONObject, snapshot: JSONObject? = null, id: String = snapshot?.s("id") ?: uuid(), extra: JSONObject? = null) {
        form = draftPool.optJSONObject("$mode:$id")?.copyJson() ?: obj("mode" to mode, "id" to id, "data" to data, "snapshot" to snapshot, "extra" to extra, "context_id" to contextId)
        error = null; if (snapshot == null || draftPool.has("$mode:$id")) persist()
    }
    fun change(key: String, value: Any?) { if (busy) return; form = form?.copyJson()?.apply { o("data").put(key, value ?: JSONObject.NULL) }; persist() }
    fun replaceData(data: JSONObject) { if (busy) return; form = form?.copyJson()?.apply { put("data", data) }; persist() }
    private fun updateDraftList() { drafts = draftPool.keys().asSequence().mapNotNull { draftPool.optJSONObject(it) }.toList() }
    private fun persist() {
        val frozen = form?.copyJson() ?: return
        val serial = ++draftSerial; notice = "正在保存草稿…"
        viewModelScope.launch { draftMutex.withLock {
            try { val updated = draftPool.copyJson().put("${frozen.s("mode")}:${frozen.s("id")}", frozen); repo.saveDraft(draftKey, updated, frozen.s("context_id")); if (frozen.s("context_id") != contextId) return@withLock; draftPool = updated; updateDraftList(); if (serial == draftSerial) notice = "已保存到本机，尚未提交" }
            catch (e: Exception) { error = "草稿保存失败：${e.message}" }
        } }
    }
    fun restore(row: JSONObject) { form = row.copyJson(); error = null }
    fun closeForm() { form = null; notice = "本机草稿已保留" }
    private suspend fun removeDraft(id: String, expectedContext: String = contextId, mode: String? = form?.s("mode")) { draftMutex.withLock { val updated = draftPool.copyJson().apply { remove("$mode:$id") }; repo.saveDraft(draftKey, updated, expectedContext); draftPool = updated; updateDraftList() } }
    fun discard() = run { form?.let { removeDraft(it.s("id")) }; form = null }
    fun todoFields(snapshot: JSONObject): JSONObject = obj("title" to snapshot.s("title"), "completed" to snapshot.optBoolean("completed"), "completed_at" to snapshot.opt("completed_at"), "deadline" to snapshot.opt("deadline"), "plan" to snapshot.opt("plan"), "extra_plans" to (snapshot.optJSONArray("extra_plans") ?: JSONArray()), "relations" to snapshot.opt("relations"), "skipped" to snapshot.optBoolean("skipped"))
    fun openTodo(snapshot: JSONObject? = null, parent: String? = null, projectId: String? = null) {
        val data = snapshot?.let(::todoFields) ?: obj("title" to "", "completed" to false, "completed_at" to null, "deadline" to null, "plan" to null, "extra_plans" to JSONArray(), "relations" to if (parent != null || projectId != null) obj("parent_id" to parent, "primary_project_id" to projectId, "project_ids" to JSONArray()) else null, "skipped" to false)
        begin("todo", data, snapshot)
    }
    fun openTodoById(id: String) { todos.firstOrNull { it.s("id") == id }?.let(::openTodo) }
    fun newProject(snapshot: JSONObject? = null, parent: String? = null) = begin("project", snapshot?.o("data")?.copyJson() ?: obj("kind" to "project", "title" to "", "description" to null, "start_date" to null, "end_date" to null, "parent_id" to parent), snapshot)
    fun newEvent(snapshot: JSONObject? = null) {
        if (snapshot != null && snapshot.has("series_id")) { seriesAction = snapshot; return }
        val data = snapshot?.o("data")?.copyJson() ?: obj("title" to "", "description" to null, "location" to null, "time" to obj("type" to "all_day", "start_date" to selectedDate.toString(), "end_date" to selectedDate.plusDays(1).toString()))
        begin("event", data, snapshot)
    }
    fun newEventSeries(snapshot: JSONObject? = null) {
        val data = snapshot?.o("data")
        begin("event-series", obj("event" to (data?.o("event")?.copyJson() ?: obj("title" to "", "description" to null, "location" to null, "time" to obj("type" to "all_day", "start_date" to selectedDate.toString(), "end_date" to selectedDate.plusDays(1).toString()))), "rule" to (data?.o("rule")?.copyJson() ?: emptyRule())), snapshot)
    }
    fun editInstance(instance: JSONObject) { seriesAction = null; begin("event-instance", instance.o("data").copyJson(), instance, extra = obj("series_id" to instance.s("series_id"), "position" to instance.getLong("position"))) }
    fun editWholeSeries(instance: JSONObject) = run { seriesAction = null; val r = repo.get("/event-series/${enc(instance.s("series_id"))}"); newEventSeries(r.o("series")) }
    fun inspectExceptions(series: JSONObject) = run { exceptions = repo.get("/event-series/${enc(series.s("id"))}/exceptions") }
    fun restoreException(series: JSONObject, position: Long) = run {
        mutate("/event-series/${enc(series.s("id"))}/instances/$position/restore", "POST", obj("request_id" to uuid(), "base_version" to series.getLong("version")))
        exceptions = repo.get("/event-series/${enc(series.s("id"))}/exceptions"); refreshData()
    }
    fun cancelInstance(instance: JSONObject) = run {
        mutate("/event-series/${enc(instance.s("series_id"))}/instances/${instance.getLong("position")}", "DELETE", obj("request_id" to uuid(), "base_version" to instance.getLong("version")))
        seriesAction = null; refreshData()
    }
    fun newTodoSeries(snapshot: JSONObject? = null) {
        if (snapshot == null) begin("todo-series", obj("title" to "", "start_date" to today.toString(), "rule" to emptyRule(), "relations" to null, "ended_on" to null))
        else run { val r = repo.get("/todo-series/${enc(snapshot.s("id"))}"); begin("todo-series", r.o("todo_series").o("data").copyJson(), r.o("todo_series"), extra = obj("rule_locked" to r.optBoolean("rule_locked"))) }
    }
    fun endTodoSeries(snapshot: JSONObject, date: String) = run { TimeRules.date(date); mutate("/todo-series/${enc(snapshot.s("id"))}/end", "POST", obj("request_id" to uuid(), "base_version" to snapshot.getLong("version"), "date" to date)); refreshData() }
    fun materialize(row: JSONObject, action: String) = run {
        val body = obj("request_id" to uuid(), "series_version" to row.getLong("series_version"), "action" to action)
        if (action == "complete") body.put("completed_at", Instant.now().toString())
        val r = mutate("/todo-series/${enc(row.s("series_id"))}/occurrences/${row.s("nominal_date")}/materialize", "POST", body)
        refreshData()
        if (action == "open") r.optJSONObject("todo")?.let(::openTodo)
    }
    fun toggleTodo(snapshot: JSONObject) = run {
        require(!snapshot.optBoolean("skipped")) { "请先恢复已跳过的发生项" }
        val fields = todoFields(snapshot).apply { remove("skipped"); put("request_id", uuid()); put("base_version", snapshot.getLong("version")); put("completed", !snapshot.optBoolean("completed")); put("completed_at", if (snapshot.optBoolean("completed")) JSONObject.NULL else Instant.now().toString()) }
        mutate("/todos/${enc(snapshot.s("id"))}/scheduled-details", "PUT", fields); refreshData()
    }
    fun setSkipped(snapshot: JSONObject, skipped: Boolean) = run { mutate("/todos/${enc(snapshot.s("id"))}/skip", "PUT", obj("request_id" to uuid(), "base_version" to snapshot.getLong("version"), "skipped" to skipped)); refreshData() }
    fun delete(mode: String, snapshot: JSONObject) = run {
        val path = when (mode) { "todo" -> "/todos"; "project" -> "/projects"; "event" -> "/events"; "todo-series" -> "/todo-series"; "event-series" -> "/event-series"; else -> error("请从发生项菜单取消") }
        mutate("$path/${enc(snapshot.s("id"))}", "DELETE", obj("request_id" to uuid(), "base_version" to snapshot.getLong("version")))
        removeDraft(snapshot.s("id"), mode = mode); form = null; refreshData()
    }
    private suspend fun mutate(path: String, method: String, body: JSONObject, expectedContext: String = contextId) = repo.command(path, method, body, expectedContext)
    fun save() = run {
        val f = requireNotNull(form).copyJson(); val data = f.o("data"); val snapshot = f.optJSONObject("snapshot")
        val base = snapshot?.getLong("version") ?: 0L
        val body = obj("request_id" to uuid(), "base_version" to base)
        var method = if (snapshot == null) "POST" else "PUT"
        val path = when (f.s("mode")) {
            "todo" -> {
                validateTodo(data)
                if (snapshot == null || !snapshot.has("source")) data.remove("skipped")
                data.keys().forEach { body.put(it, data.get(it)) }
                if (snapshot == null) { body.put("id", f.s("id")); "/todos" }
                else "/todos/${enc(f.s("id"))}/" + if (snapshot.has("source")) "recurring-details" else "scheduled-details"
            }
            "project" -> {
                require(data.s("title").isNotBlank()) { "请输入标题" }
                listOf("start_date", "end_date").forEach { if (data.s(it).isNotBlank()) TimeRules.date(data.s(it)) else data.put(it, JSONObject.NULL) }
                require(data.s("start_date").isBlank() || data.s("end_date").isBlank() || data.s("start_date") <= data.s("end_date")) { "结束日期不能早于开始日期" }
                body.put("data", data)
                if (snapshot == null) { body.put("id", f.s("id")); "/projects" } else "/projects/${enc(f.s("id"))}"
            }
            "event", "event-instance" -> {
                validateEvent(data); body.put("data", data)
                if (f.s("mode") == "event-instance") { method = "PUT"; "/event-series/${enc(f.o("extra").s("series_id"))}/instances/${f.o("extra").getLong("position")}" }
                else if (snapshot == null) { body.put("id", f.s("id")); "/events" } else "/events/${enc(f.s("id"))}"
            }
            "event-series" -> {
                validateEvent(data.o("event")); validateRule(data.o("rule")); body.put("data", data.o("event")); body.put("rule", data.o("rule"))
                if (snapshot == null) { body.put("id", f.s("id")); "/event-series" } else "/event-series/${enc(f.s("id"))}"
            }
            "todo-series" -> {
                require(data.s("title").isNotBlank()) { "请输入标题" }; TimeRules.date(data.s("start_date")); validateRule(data.o("rule")); body.put("data", data)
                if (snapshot == null) { body.put("id", f.s("id")); "/todo-series" } else "/todo-series/${enc(f.s("id"))}"
            }
            else -> error("未知表单")
        }
        mutate(path, method, body, f.s("context_id"))
        require(f.s("context_id") == repo.state.value.contextId) { "接入上下文已改变，原草稿留在原上下文供核对" }
        removeDraft(f.s("id"), f.s("context_id"), f.s("mode")); if (form?.s("id") == f.s("id") && form?.s("mode") == f.s("mode")) form = null; notice = "已保存到服务器"; refreshData()
    }
    private fun validateTodo(data: JSONObject) {
        require(data.s("title").isNotBlank()) { "请输入标题" }
        data.optJSONObject("deadline")?.let { if (it.s("type") == "date") TimeRules.date(it.s("date")) else { TimeRules.instant(it.s("at")); ZoneId.of(it.s("time_zone")) } }
        val plans = listOfNotNull(data.optJSONObject("plan")) + data.rows("extra_plans")
        require(plans.size <= 32 && (data.optJSONObject("plan") != null || data.rows("extra_plans").isEmpty())) { "执行时段最多 32 个且必须有首段" }
        plans.forEach { TimeRules.interval(it.s("start_at"), it.s("end_at"), it.s("time_zone")) }
        if (!data.optBoolean("completed")) data.put("completed_at", JSONObject.NULL)
        if (data.s("completed_at").isNotBlank()) TimeRules.instant(data.s("completed_at"))
        require(!(data.optBoolean("skipped") && data.optBoolean("completed"))) { "跳过的发生项不能同时完成" }
    }
    private fun validateEvent(data: JSONObject) {
        require(data.s("title").isNotBlank()) { "请输入标题" }
        val time = data.o("time")
        if (time.s("type") == "all_day") require(TimeRules.date(time.s("end_date")) > TimeRules.date(time.s("start_date"))) { "全天事件结束日期为不包含的次日，必须晚于开始日期" }
        else TimeRules.interval(time.s("start_at"), time.s("end_at"), time.s("time_zone"))
    }
    private fun validateRule(rule: JSONObject) {
        require(rule.getInt("interval") in 1..1000) { "重复间隔为 1–1000" }
        if (rule.s("frequency") == "weekly") require((rule.optJSONArray("weekdays")?.length() ?: 0) > 0) { "请选择每周日期，包含起始日的星期" }
        when (rule.o("ending").s("type")) { "count" -> require(rule.o("ending").getInt("count") in 1..1000000) { "次数为 1–1000000" }; "until" -> TimeRules.date(rule.o("ending").s("date")) }
    }
    companion object { fun factory(repo: HubRepository) = object : ViewModelProvider.Factory { @Suppress("UNCHECKED_CAST") override fun <T : ViewModel> create(modelClass: Class<T>): T = TimeViewModel(repo) as T } }
}
