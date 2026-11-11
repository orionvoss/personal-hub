package dev.personalhub.time

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.platform.testTag
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.personalhub.shared.HubRepository
import org.json.JSONObject
import java.time.*

@Composable fun TimeApp(repo: HubRepository) {
    val vm: TimeViewModel = viewModel(factory = TimeViewModel.factory(repo))
    val state by repo.state.collectAsState()
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, vm) {
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_RESUME) vm.onResume() }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }
    LaunchedEffect(state.revision, state.connected, state.contextId) { vm.contextChanged(state.contextId); if (state.connected || state.offline) vm.refresh() }
    var showDrafts by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            listOf("待办", "日历", "项目", "重复").forEachIndexed { index, title -> FilterChip(vm.tab == index, { vm.chooseTab(index) }, label = { Text(title) }, modifier = Modifier.weight(1f)) }
        }
        if (vm.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        vm.error?.let { Text(it, Modifier.padding(horizontal = 16.dp, vertical = 6.dp), color = MaterialTheme.colorScheme.error) }
        if (vm.drafts.isNotEmpty() && vm.form == null) TextButton({ showDrafts = true }, Modifier.padding(horizontal = 8.dp)) { Text("本机草稿 ${vm.drafts.size} 份") }
        when (vm.tab) { 0 -> TodoPage(vm); 1 -> CalendarPage(vm); 2 -> ProjectPage(vm); else -> RecurringPage(vm) }
    }
    vm.form?.let { key(it.s("mode"), it.s("id")) { TimeForm(vm) } }
    vm.seriesAction?.let { instance -> SeriesActionDialog(vm, instance) }
    vm.exceptions?.let { result -> ExceptionDialog(vm, result) }
    if (showDrafts) AlertDialog(onDismissRequest = { showDrafts = false }, title = { Text("本机草稿") }, text = {
        LazyColumn(Modifier.heightIn(max = 400.dp)) { items(vm.drafts, key = { it.s("mode") + ":" + it.s("id") }) { draft ->
            TextButton({ showDrafts = false; vm.restore(draft) }, Modifier.fillMaxWidth()) { Text(draft.o("data").s("title", draft.o("data").o("event").s("title")).ifBlank { "未命名草稿" }) }
        } }
    }, confirmButton = { TextButton({ showDrafts = false }) { Text("关闭") } })
}

@Composable private fun TodoPage(vm: TimeViewModel) {
    var filters by rememberSaveable { mutableStateOf(false) }
    val result = vm.todoList
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button({ vm.openTodo() }) { Text("新建待办") }
                OutlinedButton({ filters = !filters }) { Text("筛选") }
                TextButton(vm::refresh, enabled = !vm.busy) { Text("刷新") }
            }
            if (filters) {
                TimeChoice("状态", vm.status, listOf("incomplete" to "未完成", "completed" to "已完成", "skipped" to "已跳过", "all" to "全部"), { vm.setFilters(nextStatus = it) })
                TimeChoice("截止", vm.due, listOf("all" to "全部", "today" to "今天", "overdue" to "逾期", "future" to "未来", "none" to "无截止"), { vm.setFilters(nextDue = it) })
                TimeChoice("计划", vm.planFilter, listOf("all" to "全部", "today" to "今日计划", "none" to "未安排"), { vm.setFilters(nextPlan = it) })
                TimeDate("重复预览开始", vm.occurrenceStart, { vm.occurrenceStart = it })
                TimeDate("重复预览结束（不含）", vm.occurrenceEnd, { vm.occurrenceEnd = it })
                TextButton(vm::refresh) { Text("应用预览范围") }
            }
            result?.o("reference")?.let { Text("分类参考日 ${it.s("today")} · ${it.s("time_zone")}", style = MaterialTheme.typography.bodySmall) }
        }
        items(result?.rows("todos") ?: emptyList(), key = { it.s("id") }) { TodoCard(vm, it) }
        if (result?.rows("occurrences")?.isNotEmpty() == true) item { Text("未建立重复待办 · ${vm.occurrenceStart} 至 ${vm.occurrenceEnd}（不含）", style = MaterialTheme.typography.titleMedium) }
        items(result?.rows("occurrences") ?: emptyList(), key = { it.s("todo_id") }) { OccurrenceCard(vm, it) }
        if (result != null && result.rows("todos").isEmpty() && result.rows("occurrences").isEmpty()) item { Text("当前条件没有待办。") }
    }
}

@Composable private fun TodoCard(vm: TimeViewModel, todo: JSONObject, extraLabel: String? = null) {
    val state by vm.repo.state.collectAsState()
    val writable = state.connected && state.baselineReady && !state.offline && !state.pending && !vm.busy
    OutlinedCard(Modifier.fillMaxWidth().testTag("todo-row:${todo.s("id")}").clickable { vm.openTodo(todo) }) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(todo.s("title"), style = MaterialTheme.typography.titleMedium)
            if (extraLabel != null) Text(extraLabel, color = MaterialTheme.colorScheme.primary)
            val deadline = todo.optJSONObject("deadline")
            if (deadline != null) Text("截止 " + if (deadline.s("type") == "date") deadline.s("date") else shortMoment(deadline.s("at"), vm.zone), style = MaterialTheme.typography.bodySmall)
            val count = (if (todo.optJSONObject("plan") != null) 1 else 0) + todo.rows("extra_plans").size
            if (count > 0) Text("$count 个执行时段", style = MaterialTheme.typography.bodySmall)
            val primary = todo.o("relations").s("primary_project_id")
            if (primary.isNotBlank()) Text(vm.projects.firstOrNull { it.s("id") == primary }?.o("data")?.s("title") ?: "归属项目尚不可用", style = MaterialTheme.typography.bodySmall)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (todo.optBoolean("skipped")) TextButton({ vm.setSkipped(todo, false) }, enabled = writable) { Text("恢复这一次") }
                else TextButton({ vm.toggleTodo(todo) }, modifier = Modifier.testTag("todo-completion:${todo.s("id")}"), enabled = writable) { Text(if (todo.optBoolean("completed")) "取消完成" else "完成") }
                TextButton({ vm.openTodo(todo) }) { Text("详情") }
            }
            if (todo.optBoolean("completed")) Text("完成时间：${todo.s("completed_at").ifBlank { "未记录" }}", style = MaterialTheme.typography.bodySmall)
        }
    }
}

@Composable private fun OccurrenceCard(vm: TimeViewModel, row: JSONObject) {
    val state by vm.repo.state.collectAsState()
    val writable = state.connected && state.baselineReady && !state.offline && !state.pending && !vm.busy
    var skip by remember { mutableStateOf(false) }
    OutlinedCard(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(row.s("title"), style = MaterialTheme.typography.titleMedium)
            Text("${row.s("nominal_date")} · 重复预览，尚未建立", style = MaterialTheme.typography.bodySmall)
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                TextButton({ vm.materialize(row, "open") }, enabled = writable) { Text("建立并编辑") }
                TextButton({ vm.materialize(row, "complete") }, modifier = Modifier.testTag("occurrence-complete:${row.s("todo_id")}"), enabled = writable) { Text("完成这一次") }
                TextButton({ skip = true }, enabled = writable) { Text("跳过") }
            }
        }
    }
    if (skip) AlertDialog(onDismissRequest = { skip = false }, title = { Text("跳过这一次？") }, text = { Text("这会保存一个已跳过实例，稍后可明确恢复。") }, confirmButton = { TextButton({ skip = false; vm.materialize(row, "skip") }) { Text("确认跳过") } }, dismissButton = { TextButton({ skip = false }) { Text("取消") } })
}

@Composable private fun CalendarPage(vm: TimeViewModel) {
    var settings by rememberSaveable { mutableStateOf(false) }
    var zone by rememberSaveable(vm.zone) { mutableStateOf(vm.zone) }
    val result = vm.calendar
    val selected = vm.selectedDate
    val zoneId = runCatching { ZoneId.of(vm.zone) }.getOrDefault(ZoneId.of("Asia/Hong_Kong"))
    val start = selected.atStartOfDay(zoneId).toInstant(); val end = selected.plusDays(1).atStartOfDay(zoneId).toInstant()
    fun overlaps(time: JSONObject): Boolean = runCatching {
        if (time.s("type") == "all_day") time.s("start_date") <= selected.toString() && time.s("end_date") > selected.toString()
        else TimeRules.instant(time.s("start_at")) < end && TimeRules.instant(time.s("end_at")) > start
    }.getOrDefault(false)
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                TextButton({ vm.moveCalendar(-1) }) { Text("上${if (vm.calendarView == "week") "周" else "月"}") }
                Text(vm.anchor.toString().take(7), style = MaterialTheme.typography.titleLarge)
                TextButton({ vm.moveCalendar(1) }) { Text("下${if (vm.calendarView == "week") "周" else "月"}") }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                FilterChip(vm.calendarView == "month", { vm.setCalendar(view = "month") }, label = { Text("月") })
                FilterChip(vm.calendarView == "week", { vm.setCalendar(view = "week") }, label = { Text("周") })
                TextButton(vm::calendarToday) { Text("今天") }
                TextButton({ settings = !settings }) { Text("显示设置") }
            }
            if (settings) {
                TimeField("显示时区", zone, { zone = it })
                TextButton({ vm.setCalendar(timeZone = zone) }) { Text("应用时区") }
                val choices = vm.categories.split(',').toSet()
                listOf("events" to "事件", "todo_plans" to "执行时段", "todo_deadlines" to "截止／重复待办").forEach { (id, label) -> TimeToggle(label, id in choices, { on ->
                    val next = if (on) choices.filter { it != "none" }.toSet() + id else choices - id
                    vm.setCalendar(category = if (next.isEmpty()) "none" else next.joinToString(","))
                }) }
            }
            CalendarGrid(vm)
            Text("$selected · ${vm.zone}", style = MaterialTheme.typography.titleMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button({ vm.newEvent() }) { Text("新建事件") }
                OutlinedButton({ vm.openTodo(); vm.change("deadline", obj("type" to "date", "date" to selected.toString())) }) { Text("新建待办") }
            }
        }
        items(result?.rows("events")?.filter { overlaps(it.o("data").o("time")) } ?: emptyList(), key = { "event:${it.s("id")}" }) { event ->
            OutlinedCard(Modifier.fillMaxWidth().clickable { vm.newEvent(event) }) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(event.o("data").s("title"), style = MaterialTheme.typography.titleMedium)
                    val time = event.o("data").o("time")
                    Text(if (time.s("type") == "all_day") "全天 · ${time.s("start_date")} 至 ${time.s("end_date")}（不含）" else "${shortMoment(time.s("start_at"), vm.zone)} — ${shortMoment(time.s("end_at"), vm.zone)}")
                    if (event.has("series_id")) Text("重复事件 · ${if (event.optBoolean("exception")) "已改单次" else "系列发生项"}", style = MaterialTheme.typography.bodySmall)
                    if (event.o("data").s("location").isNotBlank()) Text(event.o("data").s("location"), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        items(result?.rows("todo_plans")?.filter { overlaps(it.o("execution_plan")) } ?: emptyList(), key = { "plan:${it.s("id")}:${it.optInt("plan_index")}" }) { todo -> TodoCard(vm, todo, "时段 ${todo.optInt("plan_index") + 1} · ${shortMoment(todo.o("execution_plan").s("start_at"), vm.zone)}") }
        items(result?.rows("todos")?.filter { todo ->
            val d = todo.o("deadline"); if (d.s("type") == "date") d.s("date") == selected.toString() else runCatching { TimeRules.instant(d.s("at")).atZone(zoneId).toLocalDate() == selected }.getOrDefault(false)
        } ?: emptyList(), key = { "deadline:${it.s("id")}" }) { TodoCard(vm, it, "截止") }
        items(result?.rows("todo_occurrences")?.filter { it.s("nominal_date") == selected.toString() } ?: emptyList(), key = { "preview:${it.s("todo_id")}" }) { OccurrenceCard(vm, it) }
    }
}

@Composable private fun CalendarGrid(vm: TimeViewModel) {
    val first = if (vm.calendarView == "week") vm.anchor.minusDays(vm.anchor.dayOfWeek.value.toLong() - 1) else vm.anchor.withDayOfMonth(1).let { it.minusDays(it.dayOfWeek.value.toLong() - 1) }
    val rows = if (vm.calendarView == "week") 1 else ((vm.anchor.withDayOfMonth(1).dayOfWeek.value - 1 + vm.anchor.lengthOfMonth() + 6) / 7)
    Column(Modifier.fillMaxWidth()) {
        Row { listOf("一", "二", "三", "四", "五", "六", "日").forEach { Text(it, Modifier.weight(1f).padding(8.dp), style = MaterialTheme.typography.labelMedium) } }
        repeat(rows) { week -> Row {
            repeat(7) { column ->
                val date = first.plusDays((week * 7 + column).toLong())
                val selected = date == vm.selectedDate
                Surface(onClick = { vm.selectCalendarDate(date) }, modifier = Modifier.weight(1f).padding(2.dp), color = if (selected) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surface,
                    shape = MaterialTheme.shapes.small) {
                    Column(Modifier.height(42.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
                        Text(date.dayOfMonth.toString(), color = if (date.month == vm.anchor.month || vm.calendarView == "week") MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.outline)
                        if (date == vm.today) Text("今", style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
        } }
    }
}

@Composable private fun ProjectPage(vm: TimeViewModel) {
    val selected = vm.project
    BackHandler(selected != null) { vm.selectProject("") }
    val projects = vm.projects
    val ordered = remember(projects) {
        val grouped = projects.groupBy { it.o("data").s("parent_id") }
        val visited = mutableSetOf<String>(); val result = mutableListOf<Pair<JSONObject, Int>>()
        fun visit(row: JSONObject, depth: Int) {
            if (!visited.add(row.s("id"))) return
            result += row to depth
            grouped[row.s("id")].orEmpty().sortedBy { it.o("data").s("title") }.forEach { visit(it, depth + 1) }
        }
        grouped[""].orEmpty().sortedBy { it.o("data").s("title") }.forEach { visit(it, 0) }
        projects.filter { it.s("id") !in visited }.forEach { visit(it, 0) }
        result
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (selected == null) {
            item { Button({ vm.newProject() }) { Text("新建项目／时期") } }
            items(ordered, key = { it.first.s("id") }) { (project, depth) ->
                OutlinedCard(Modifier.fillMaxWidth().padding(start = (depth.coerceAtMost(8) * 12).dp).clickable { vm.selectProject(project.s("id")) }) {
                    Column(Modifier.padding(14.dp)) { Text(project.o("data").s("title"), style = MaterialTheme.typography.titleMedium); Text(if (project.o("data").s("kind") == "period") "时期" else "项目", style = MaterialTheme.typography.bodySmall) }
                }
            }
        } else {
            val d = selected.o("data")
            item {
                TextButton({ vm.selectProject("") }) { Text("全部项目") }
                Text(d.s("title"), style = MaterialTheme.typography.headlineSmall)
                if (d.s("description").isNotBlank()) Text(d.s("description"))
                Text("${d.s("start_date", "未设开始")} — ${d.s("end_date", "未设结束")}", style = MaterialTheme.typography.bodySmall)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    TextButton({ vm.newProject(selected) }) { Text("编辑／移动") }
                    TextButton({ vm.newProject(parent = selected.s("id")) }) { Text("新建下级") }
                    TextButton({ vm.openTodo(projectId = selected.s("id")) }) { Text("在此新建待办") }
                }
                if (d.s("parent_id").isNotBlank()) TextButton({ vm.selectProject(d.s("parent_id")) }) { Text("打开父项目／时期") }
            }
            items(projects.filter { it.o("data").s("parent_id") == selected.s("id") }, key = { "child:${it.s("id")}" }) { child -> TextButton({ vm.selectProject(child.s("id")) }) { Text("下级：${child.o("data").s("title")}") } }
            item { Text("直接归属或关联的待办", style = MaterialTheme.typography.titleMedium) }
            items(vm.todos.filter { it.o("relations").s("primary_project_id") == selected.s("id") || selected.s("id") in it.o("relations").strings("project_ids") }, key = { it.s("id") }) { TodoCard(vm, it) }
        }
    }
}

@Composable private fun RecurringPage(vm: TimeViewModel) {
    var events by rememberSaveable { mutableStateOf(false) }
    var endSeries by remember { mutableStateOf<JSONObject?>(null) }
    var endDate by rememberSaveable { mutableStateOf(vm.today.toString()) }
    val state by vm.repo.state.collectAsState()
    val writable = state.connected && state.baselineReady && !state.pending && !state.offline
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                FilterChip(!events, { events = false }, label = { Text("重复待办") })
                FilterChip(events, { events = true }, label = { Text("重复事件") })
            }
            Button({ if (events) vm.newEventSeries() else vm.newTodoSeries() }) { Text("新建系列") }
            Text("日历可查看发生项；查询和刷新不会建立待办实例。", style = MaterialTheme.typography.bodySmall)
        }
        items(if (events) vm.eventSeries else vm.todoSeries, key = { it.s("id") }) { series ->
            val d = series.o("data"); val event = d.o("event")
            OutlinedCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(if (events) event.s("title") else d.s("title"), style = MaterialTheme.typography.titleMedium)
                    Text(ruleSummary(d.o("rule")), style = MaterialTheme.typography.bodySmall)
                    if (!events) Text("起始 ${d.s("start_date")}" + if (d.s("ended_on").isBlank()) "" else " · 结束 ${d.s("ended_on")}")
                    Row(Modifier.horizontalScroll(rememberScrollState())) {
                        TextButton({ if (events) vm.newEventSeries(series) else vm.newTodoSeries(series) }) { Text("编辑") }
                        if (events) TextButton({ vm.inspectExceptions(series) }) { Text("单次例外") }
                        else if (d.s("ended_on").isBlank()) TextButton({ endDate = vm.today.toString(); endSeries = series }, enabled = writable) { Text("结束系列") }
                    }
                }
            }
        }
    }
    endSeries?.let { series -> AlertDialog(onDismissRequest = { endSeries = null }, title = { Text("结束重复待办") }, text = {
        Column { TimeDate("保留到日期（含当天）", endDate, { endDate = it }); Text("此日期之后的未建立预览消失；已经建立的实例保持。") }
    }, confirmButton = { TextButton({ endSeries = null; vm.endTodoSeries(series, endDate) }) { Text("确认结束") } }, dismissButton = { TextButton({ endSeries = null }) { Text("取消") } }) }
}

private fun ruleSummary(rule: JSONObject): String {
    val unit = mapOf("daily" to "天", "weekly" to "周", "monthly" to "月", "yearly" to "年")[rule.s("frequency")] ?: "周期"
    val ending = rule.o("ending")
    return "每 ${rule.s("interval")} $unit · " + when (ending.s("type")) { "count" -> "${ending.s("count")} 次"; "until" -> "至 ${ending.s("date")}"; else -> "无限" }
}

@Composable private fun SeriesActionDialog(vm: TimeViewModel, instance: JSONObject) {
    var cancel by remember { mutableStateOf(false) }
    val state by vm.repo.state.collectAsState()
    val writable = state.connected && state.baselineReady && !state.pending && !state.offline
    AlertDialog(onDismissRequest = { vm.seriesAction = null }, title = { Text(instance.o("data").s("title")) }, text = {
        Column {
            Text("${instance.s("nominal_date")} · 系列发生项")
            TextButton({ vm.editInstance(instance) }) { Text("只编辑这一次") }
            TextButton({ vm.editWholeSeries(instance) }) { Text("编辑整个系列") }
            TextButton({ cancel = true }, enabled = writable) { Text("取消这一次") }
        }
    }, confirmButton = { TextButton({ vm.seriesAction = null }) { Text("关闭") } })
    if (cancel) AlertDialog(onDismissRequest = { cancel = false }, title = { Text("取消这次事件？") }, text = { Text("保留整个系列，稍后可以在单次例外中恢复。") }, confirmButton = { TextButton({ cancel = false; vm.cancelInstance(instance) }) { Text("确认取消") } }, dismissButton = { TextButton({ cancel = false }) { Text("返回") } })
}

@Composable private fun ExceptionDialog(vm: TimeViewModel, result: JSONObject) {
    val series = result.o("series")
    val state by vm.repo.state.collectAsState()
    val writable = state.connected && state.baselineReady && !state.pending && !state.offline && !vm.busy
    AlertDialog(onDismissRequest = { vm.exceptions = null }, title = { Text("单次例外") }, text = {
        LazyColumn(Modifier.heightIn(max = 420.dp)) {
            items(series.o("data").rows("exceptions"), key = { it.getLong("position") }) { exception ->
                val position = exception.getLong("position")
                val metadata = result.rows("positions").firstOrNull { it.getLong("position") == position }
                Column {
                    Text("${metadata?.s("nominal_date") ?: "第 $position 次"} · ${if (exception.optBoolean("cancelled")) "已取消" else "已修改"}")
                    TextButton({ vm.restoreException(series, position) }, enabled = writable) { Text("恢复系列原安排") }
                }
            }
            if (series.o("data").rows("exceptions").isEmpty()) item { Text("没有单次例外。") }
        }
    }, confirmButton = { TextButton({ vm.exceptions = null }) { Text("关闭") } })
}
