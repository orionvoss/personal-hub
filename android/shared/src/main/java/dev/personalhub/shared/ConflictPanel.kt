package dev.personalhub.shared

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

@Composable
internal fun ConflictPanel(repo: HubRepository) {
    val coroutine = rememberCoroutineScope()
    var rows by remember { mutableStateOf<List<JSONObject>>(emptyList()) }
    var selected by remember { mutableStateOf<JSONObject?>(null) }
    var message by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    fun run(action: suspend () -> Unit) {
        if (busy) return
        busy = true
        coroutine.launch { try { action() } catch (e: Exception) { message = e.message ?: "未完成" } finally { busy = false } }
    }
    suspend fun load() {
        val loaded = mutableListOf<JSONObject>()
        var after = ""
        do {
            val page = repo.get("/sync/conflicts" + if (after.isEmpty()) "" else "?after=$after")
            check(page.exactLong("conflict_api_version") == 1L)
            loaded += page.getJSONArray("conflicts").objects()
            if (!page.getBoolean("has_more")) break
            val next = page.getString("next_after"); check(next != after); after = next
        } while (true)
        rows = loaded
    }
    suspend fun open(id: String) { selected = repo.get("/sync/conflicts/$id").getJSONObject("conflict") }
    suspend fun apply(conflict: JSONObject, decision: String) {
        repo.command("/sync/conflicts/${conflict.getString("id")}/apply", "POST", json("decision_id" to decision))
        open(conflict.getString("id")); load(); message = "处理决定已确认。原草稿仍保留供核对。"
    }
    suspend fun decide(conflict: JSONObject, local: Boolean) {
        val current = conflict.optJSONObject("current")
        val id = newId()
        val recreate = local && current?.optBoolean("deleted") == true
        val decision = json("decision_id" to id, "expected_version" to (current?.exactLong("version") ?: 0),
            "action" to if (!local) "keep_remote" else if (recreate) "recreate" else "submit", "confirm" to true)
        if (local) decision.put("command", ConflictCommands.candidate(conflict, id, recreate))
        repo.command("/sync/conflicts/${conflict.getString("id")}/decision", "POST", decision)
        apply(conflict, id)
    }
    LaunchedEffect(repo) { run { load() } }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("并发修改待确认", style = MaterialTheme.typography.headlineSmall)
        Text("比较共同旧值、本机候选与服务器内容后再选择。不会自动合并不同字段。")
        TextButton(onClick = { run { selected = null; load() } }, enabled = !busy) { Text("刷新冲突列表") }
        if (rows.isEmpty()) Text("没有待处理冲突")
        rows.forEach { row -> OutlinedButton(onClick = { run { open(row.getString("id")) } }, enabled = !busy) {
            Text("${row.getString("entity_type")} · ${row.getString("entity_id").take(16)}")
        } }
        selected?.let { conflict ->
            if (conflict.getString("entity_type") == "vault") Text("请在密码库解锁后处理密文冲突。")
            else {
                listOf("base" to "共同旧值", "local" to "本机候选", "remote" to "冲突时服务器", "current" to "现在服务器").forEach { (key,label) ->
                    Card(Modifier.fillMaxWidth()) { Column(Modifier.padding(12.dp)) {
                        Text(label, style = MaterialTheme.typography.titleSmall)
                        Text(describe(conflict.opt(key)))
                    } }
                }
                if (!conflict.optBoolean("base_available")) Text("共同基准不可用，只可保留服务器内容。")
                val same = conflict.getString("generation") == repo.state.value.contextId.substringAfter(':')
                val canChoose = !busy && same && !conflict.optBoolean("resolved")
                Button(onClick = { run { decide(conflict, false) } }, enabled = canChoose) { Text("明确保留服务器内容") }
                val canLocal = canChoose && conflict.optBoolean("base_available") && ConflictCommands.canAdopt(conflict)
                OutlinedButton(onClick = { run { decide(conflict, true) } }, enabled = canLocal) {
                    Text(if (conflict.optJSONObject("current")?.optBoolean("deleted") == true) "将本机候选另建为新记录" else "明确采用完整本机候选")
                }
                if (!ConflictCommands.canAdopt(conflict)) Text("此操作需要在原业务页面逐项核对。候选和原操作保留，不能快捷重建。")
                conflict.optJSONArray("decisions")?.objects()?.filter { it.isNull("status") && it.getString("client_id") == repo.state.value.contextId.substringBefore(':') }?.forEach { decision ->
                    TextButton(onClick = { run { apply(conflict, decision.getString("id")) } }, enabled = canChoose) { Text("继续应用此前已保存的决定") }
                }
            }
        }
        if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        if (message.isNotEmpty()) Text(message)
    }
}
private val labels = mapOf("title" to "标题", "name" to "名称", "deleted" to "已删除", "completed" to "已完成",
    "deadline" to "截止", "plan" to "计划", "extra_plans" to "其他执行时段", "completed_at" to "完成时间", "relations" to "关系",
    "data" to "内容", "amount" to "金额", "initial" to "初始金额", "from" to "转出", "to" to "转入", "note" to "备注",
    "content" to "正文", "subject" to "主题", "body_text" to "正文", "tags" to "标签", "collection" to "分类",
    "date" to "日期", "minute" to "时间", "type" to "类型", "kind" to "类别", "version" to "版本")
private fun describe(value: Any?, depth: Int = 0): String = when (value) {
    null, JSONObject.NULL -> "无"
    is JSONObject -> value.keys().asSequence().filter { it !in setOf("id", "candidate_kind") }.joinToString("\n") {
        "  ".repeat(depth) + (labels[it] ?: it) + "：" + describe(value.opt(it), depth + 1)
    }
    is JSONArray -> (0 until value.length()).joinToString("\n") { describe(value.opt(it), depth + 1) }
    is Boolean -> if (value) "是" else "否"
    else -> value.toString()
}
