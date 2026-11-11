package dev.personalhub.time

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONArray
import org.json.JSONObject
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

@Composable internal fun TimeForm(vm: TimeViewModel) {
    val f = vm.form ?: return
    val state by vm.repo.state.collectAsState()
    val writable = state.connected && state.baselineReady && !state.offline && !state.pending
    val data = f.o("data"); val mode = f.s("mode"); val snapshot = f.optJSONObject("snapshot")
    var deleting by remember { mutableStateOf(false) }
    val title = when (mode) { "todo" -> if (snapshot == null) "新建待办" else "待办详情"; "project" -> "项目／时期"; "todo-series" -> "重复待办"; "event-series" -> "重复事件"; "event-instance" -> "仅修改这一次"; else -> "日历事件" }
    TimeEditorFrame(title, vm::closeForm, writable, vm.busy, vm::save) {
        if (!writable) Text("当前仅保存本机草稿；联网并完成同步后，核对再保存。", color = MaterialTheme.colorScheme.primary)
        when (mode) {
            "todo" -> TodoFields(vm, data, snapshot)
            "project" -> ProjectFields(vm, data)
            "event", "event-instance" -> EventFields(data, vm.zone, vm::replaceData)
            "event-series" -> {
                EventFields(data.o("event"), vm.zone) { vm.change("event", it) }
                RuleFields(data.o("rule"), eventStartDate(data.o("event"), vm.zone), { vm.change("rule", it) })
                if (snapshot != null) Text("系列已有例外保留；具体可用规则由服务端校验。", style = MaterialTheme.typography.bodySmall)
            }
            "todo-series" -> {
                TimeField("标题", data.s("title"), { vm.change("title", it) }, focus = true)
                val locked = f.o("extra").optBoolean("rule_locked")
                TimeDate("起始日期", data.s("start_date"), { vm.change("start_date", it) }, enabled = !locked)
                RuleFields(data.o("rule"), data.s("start_date"), { vm.change("rule", it) }, enabled = !locked)
                if (locked) Text("已有发生项或已结束，起始日期和规则已锁定。新规则须结束旧系列后另建。")
                RelationsFields(vm, data.optJSONObject("relations"), { vm.change("relations", it) })
                if (data.s("ended_on").isNotBlank()) Text("结束日期：${data.s("ended_on")}")
            }
        }
        vm.notice?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
        vm.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        if (snapshot != null && mode != "event-instance") TextButton({ deleting = true }, enabled = writable && !vm.busy) { Text("删除", color = MaterialTheme.colorScheme.error) }
        TextButton(vm::discard, enabled = !state.pending && !vm.busy) { Text("丢弃这份本机草稿") }
    }
    if (deleting && snapshot != null) AlertDialog(onDismissRequest = { deleting = false }, title = { Text("确认永久删除？") }, text = { Text("删除后不会复活原 ID。有子项或引用时服务端会拒绝；删除系列只移除未生成的发生项。") }, confirmButton = { TextButton({ deleting = false; vm.delete(mode, snapshot) }) { Text("确认删除") } }, dismissButton = { TextButton({ deleting = false }) { Text("取消") } })
}

@Composable private fun TodoFields(vm: TimeViewModel, data: JSONObject, snapshot: JSONObject?) {
    TimeField("标题", data.s("title"), { vm.change("title", it) }, focus = true)
    DeadlineFields(data.optJSONObject("deadline"), vm.zone) { vm.change("deadline", it) }
    var more by remember(vm.form?.s("id")) { mutableStateOf(snapshot != null || data.optJSONObject("relations") != null) }
    TextButton({ more = !more }) { Text(if (more) "收起更多选项" else "计划、完成与项目") }
    if (more) {
        TimeToggle("已完成", data.optBoolean("completed"), { complete -> vm.replaceData(data.copyJson().apply { put("completed", complete); put("completed_at", if (complete) Instant.now().toString() else JSONObject.NULL); if (complete) put("skipped", false) }) })
        if (data.optBoolean("completed")) {
            TimeMoment("实际完成时间（留空表示未记录）", data.s("completed_at"), vm.zone) { vm.change("completed_at", it.ifBlank { null }) }
            TextButton({ vm.change("completed_at", null) }) { Text("完成时间未记录") }
        }
        if (snapshot?.has("source") == true) {
            Text("重复来源：${snapshot.o("source").s("nominal_date")}；只改变这次任务。", style = MaterialTheme.typography.bodySmall)
            TimeToggle("跳过这一次", data.optBoolean("skipped"), { skipped -> vm.replaceData(data.copyJson().apply { put("skipped", skipped); if (skipped) { put("completed", false); put("completed_at", JSONObject.NULL) } }) })
        }
        PlanFields(vm, data)
        RelationsFields(vm, data.optJSONObject("relations"), { vm.change("relations", it) }, ownId = snapshot?.s("id"))
        if (snapshot != null) {
            val parent = data.o("relations").s("parent_id")
            if (parent.isNotBlank()) TextButton({ vm.openTodoById(parent) }) { Text("打开父任务") }
            val children = vm.todos.filter { it.o("relations").s("parent_id") == snapshot.s("id") }
            Text("直接子任务 ${children.size} 项", style = MaterialTheme.typography.titleMedium)
            children.forEach { child -> TextButton({ vm.openTodo(child) }) { Text((if (child.optBoolean("completed")) "✓ " else "○ ") + child.s("title")) } }
            OutlinedButton({ vm.openTodo(parent = snapshot.s("id")) }) { Text("新建子任务") }
        }
    }
}

@Composable private fun DeadlineFields(deadline: JSONObject?, zone: String, change: (JSONObject?) -> Unit) {
    val type = deadline?.s("type") ?: "none"
    TimeChoice("截止方式", type, listOf("none" to "无截止", "date" to "日期", "instant" to "准确时刻"), { next ->
        change(when (next) { "date" -> obj("type" to "date", "date" to LocalDate.now(ZoneId.of(zone)).toString()); "instant" -> obj("type" to "instant", "at" to Instant.now().toString(), "time_zone" to zone); else -> null })
    })
    if (type == "date" && deadline != null) TimeDate("截止日期", deadline.s("date"), { change(deadline.copyJson().put("date", it)) })
    if (type == "instant" && deadline != null) {
        TimeField("截止时区", deadline.s("time_zone", zone), { change(deadline.copyJson().put("time_zone", it)) })
        TimeMoment("截止时刻", deadline.s("at"), deadline.s("time_zone", zone)) { change(deadline.copyJson().put("at", it)) }
    }
}

@Composable private fun PlanFields(vm: TimeViewModel, data: JSONObject) {
    val plans = listOfNotNull(data.optJSONObject("plan")) + data.rows("extra_plans")
    fun replace(values: List<JSONObject>) { vm.replaceData(data.copyJson().put("plan", values.firstOrNull() ?: JSONObject.NULL).put("extra_plans", JSONArray(values.drop(1)))) }
    Text("执行时段 ${plans.size}/32", style = MaterialTheme.typography.titleMedium)
    plans.forEachIndexed { index, plan ->
        OutlinedCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Text("时段 ${index + 1}", style = MaterialTheme.typography.labelLarge)
                fun change(key: String, value: String) { val next = plans.map { it.copyJson() }; next[index].put(key, value); replace(next) }
                TimeField("编辑时区", plan.s("time_zone"), { change("time_zone", it) })
                TimeMoment("开始时刻", plan.s("start_at"), plan.s("time_zone")) { change("start_at", it) }
                TimeMoment("结束时刻", plan.s("end_at"), plan.s("time_zone")) { change("end_at", it) }
                TextButton({ replace(plans.filterIndexed { i, _ -> i != index }) }) { Text("移除此时段") }
            }
        }
    }
    if (plans.size < 32) OutlinedButton({
        val start = Instant.now(); replace(plans + obj("start_at" to start.toString(), "end_at" to start.plusSeconds(3600).toString(), "time_zone" to vm.zone))
    }) { Text("添加执行时段") }
    if (plans.isNotEmpty()) TextButton({ replace(emptyList()) }) { Text("清除所有时段") }
}

@Composable private fun RelationsFields(vm: TimeViewModel, relations: JSONObject?, change: (JSONObject?) -> Unit, ownId: String? = null) {
    val value = relations ?: obj("parent_id" to null, "primary_project_id" to null, "project_ids" to JSONArray())
    val projectOptions = vm.projects.map { it.s("id") to it.o("data").s("title") }
    TimeChoice("父任务", value.s("parent_id"), listOf("" to "无父任务") + vm.todos.filter { it.s("id") != ownId }.map { it.s("id") to it.s("title") }, { change(value.copyJson().put("parent_id", it.ifBlank { null } ?: JSONObject.NULL)) })
    TimeChoice("主要归属", value.s("primary_project_id"), listOf("" to "无主要归属") + projectOptions, { change(value.copyJson().put("primary_project_id", it.ifBlank { null } ?: JSONObject.NULL)) })
    var show by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    val selected = value.strings("project_ids")
    OutlinedButton({ show = true }, Modifier.fillMaxWidth()) { Text("关联项目／时期：${selected.size} 项") }
    if (show) AlertDialog(onDismissRequest = { show = false }, title = { Text("多个关联（最多 100 项）") }, text = {
        Column {
            TimeField("搜索", query, { query = it })
            LazyColumn(Modifier.heightIn(max = 360.dp)) {
                items(projectOptions.filter { it.second.contains(query, true) }, key = { it.first }) { option ->
                    val checked = option.first in selected
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(checked, { enabled -> val next = if (enabled) selected + option.first else selected - option.first; change(value.copyJson().put("project_ids", JSONArray(next))) }, enabled = checked || selected.size < 100)
                        Text(option.second)
                    }
                }
            }
        }
    }, confirmButton = { TextButton({ show = false }) { Text("完成选择") } })
    if (relations != null) TextButton({ change(null) }) { Text("清空全部关系") }
}

@Composable private fun ProjectFields(vm: TimeViewModel, data: JSONObject) {
    TimeField("标题", data.s("title"), { vm.change("title", it) }, focus = true)
    TimeChoice("类别", data.s("kind"), listOf("project" to "项目", "period" to "时期"), { vm.change("kind", it) })
    TimeField("描述", data.s("description"), { vm.change("description", it.ifBlank { null }) }, multiline = true)
    TimeDate("开始日期（可留空）", data.s("start_date"), { vm.change("start_date", it.ifBlank { null }) })
    TimeDate("结束日期（含当天，可留空）", data.s("end_date"), { vm.change("end_date", it.ifBlank { null }) })
    TimeChoice("父项目／时期", data.s("parent_id"), listOf("" to "根节点") + vm.projects.filter { it.s("id") != vm.form?.s("id") }.map { it.s("id") to it.o("data").s("title") }, { vm.change("parent_id", it.ifBlank { null }) })
    Text("日期表示范围，不自动创建事件，也不改变任务或下级日期。", style = MaterialTheme.typography.bodySmall)
}

@Composable private fun EventFields(data: JSONObject, zone: String, change: (JSONObject) -> Unit) {
    TimeField("标题", data.s("title"), { change(data.copyJson().put("title", it)) }, focus = true)
    TimeField("地点", data.s("location"), { change(data.copyJson().put("location", it.ifBlank { null } ?: JSONObject.NULL)) })
    TimeField("描述", data.s("description"), { change(data.copyJson().put("description", it.ifBlank { null } ?: JSONObject.NULL)) }, multiline = true)
    val time = data.o("time")
    fun updateTime(value: JSONObject) { change(data.copyJson().put("time", value)) }
    TimeToggle("全天事件", time.s("type") == "all_day", { allDay ->
        val day = runCatching { LocalDate.parse(eventStartDate(data, zone)) }.getOrElse { LocalDate.now(ZoneId.of(zone)) }
        updateTime(if (allDay) obj("type" to "all_day", "start_date" to day.toString(), "end_date" to day.plusDays(1).toString()) else {
            val start = day.atTime(9, 0).atZone(ZoneId.of(zone)).toInstant()
            obj("type" to "timed", "start_at" to start.toString(), "end_at" to start.plusSeconds(3600).toString(), "time_zone" to zone)
        })
    })
    if (time.s("type") == "all_day") {
        TimeDate("开始日期", time.s("start_date"), { updateTime(time.copyJson().put("start_date", it)) })
        TimeDate("结束日期（不含此日）", time.s("end_date"), { updateTime(time.copyJson().put("end_date", it)) })
        Text("单日事件的结束日期为次日。", style = MaterialTheme.typography.bodySmall)
    } else {
        TimeField("编辑时区", time.s("time_zone"), { updateTime(time.copyJson().put("time_zone", it)) })
        TimeMoment("开始时刻", time.s("start_at"), time.s("time_zone")) { updateTime(time.copyJson().put("start_at", it)) }
        TimeMoment("结束时刻", time.s("end_at"), time.s("time_zone")) { updateTime(time.copyJson().put("end_at", it)) }
    }
}

private fun eventStartDate(event: JSONObject, zone: String): String = if (event.o("time").s("type") == "all_day") event.o("time").s("start_date") else runCatching { java.time.OffsetDateTime.parse(event.o("time").s("start_at")).atZoneSameInstant(ZoneId.of(zone)).toLocalDate().toString() }.getOrDefault("")

@Composable private fun RuleFields(rule: JSONObject, startDate: String, change: (JSONObject) -> Unit, enabled: Boolean = true) {
    Text("重复规则", style = MaterialTheme.typography.titleMedium)
    TimeChoice("频率", rule.s("frequency"), listOf("daily" to "每日", "weekly" to "每周", "monthly" to "每月", "yearly" to "每年"), { frequency ->
        val weekday = runCatching { LocalDate.parse(startDate).dayOfWeek.value }.getOrDefault(1)
        change(rule.copyJson().put("frequency", frequency).put("weekdays", if (frequency == "weekly") JSONArray().put(weekday) else JSONArray()))
    }, enabled)
    TimeField("间隔", rule.s("interval"), { change(rule.copyJson().put("interval", it.toIntOrNull() ?: it)) }, enabled = enabled, number = true)
    if (rule.s("frequency") == "weekly") {
        val days = rule.optJSONArray("weekdays") ?: JSONArray()
        val selected = (0 until days.length()).map { days.getInt(it) }
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            listOf("一", "二", "三", "四", "五", "六", "日").forEachIndexed { index, name ->
                val day = index + 1
                FilterChip(day in selected, { change(rule.copyJson().put("weekdays", JSONArray((if (day in selected) selected - day else selected + day).sorted()))) }, label = { Text(name) }, enabled = enabled)
            }
        }
        Text("所选星期必须包含起始日。", style = MaterialTheme.typography.bodySmall)
    }
    val ending = rule.o("ending")
    TimeChoice("终止方式", ending.s("type"), listOf("never" to "无限", "count" to "次数", "until" to "截止日期"), { type -> change(rule.copyJson().put("ending", when (type) { "count" -> obj("type" to type, "count" to 10); "until" -> obj("type" to type, "date" to startDate); else -> obj("type" to "never") })) }, enabled)
    if (ending.s("type") == "count") TimeField("总次数", ending.s("count"), { change(rule.copyJson().put("ending", ending.copyJson().put("count", it.toIntOrNull() ?: it))) }, enabled = enabled, number = true)
    if (ending.s("type") == "until") TimeDate("最后日期（含当天）", ending.s("date"), { change(rule.copyJson().put("ending", ending.copyJson().put("date", it))) }, enabled)
}
