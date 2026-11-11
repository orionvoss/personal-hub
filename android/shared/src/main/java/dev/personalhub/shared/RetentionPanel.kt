package dev.personalhub.shared

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.time.Instant

private data class RetainedEntry(
    val id: String, val title: String, val kind: String, val context: String,
    val status: String, val at: Long, val body: String, val result: String? = null,
)

internal fun retentionSensitiveField(key: String): Boolean = key.lowercase().replace("_", "").replace("-", "") in setOf(
    "credential", "credentials", "enrollment", "accesskey", "sessiontoken", "clientsecret", "secret", "token",
    "authorization", "bearer", "password", "masterpassword", "accesstoken", "refreshtoken", "oauthstate",
)

/** The tree uses this function at every depth, including inside arrays and archived snapshots. */
internal fun retentionChildren(value: Any?): List<Pair<String, Any?>> = when (value) {
    is JSONObject -> value.keys().asSequence().filterNot(::retentionSensitiveField).map { it to value.get(it) }.toList()
    is JSONArray -> (0 until value.length()).map { "[$it]" to value.get(it) }
    else -> emptyList()
}

/** Read-only inspection. No replay, mutation, export, or credential decryption is available here. */
@Composable
internal fun RetentionPanel(repo: HubRepository) {
    val hub by repo.state.collectAsState()
    val scope = rememberCoroutineScope()
    var rows by remember { mutableStateOf<List<RetainedEntry>>(emptyList()) }
    var busy by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf("") }
    var selected by remember { mutableStateOf<String?>(null) }
    var query by remember { mutableStateOf("") }
    suspend fun load() {
        busy = true
        try {
            val drafts = repo.retainedDrafts().map { RetainedEntry("draft:${it.contextId}:${it.key}", it.key, "本机草稿", it.contextId, "尚未提交或仍需核对", it.updatedAt, it.payload) }
            val requests = repo.requestHistory().map {
                val status = when (it.state) {
                    "pending" -> "尚待核对 · 原请求已冻结"
                    "confirmed" -> "已收到有效服务器回执"
                    "rejected" -> "服务器已拒绝此请求"
                    "archived" -> "旧接入请求 · 仅供人工核对"
                    else -> "保留状态：${it.state}"
                }
                RetainedEntry("request:${it.id}", "${it.method} ${it.path}", "原请求", "${it.clientId}:${it.generation}", status, it.createdAt, it.body, it.result)
            }
            val archives = repo.retainedArchives().map { RetainedEntry("archive:${it.id}", "历史接入归档", "归档", "", "旧副本与原游标 · 仅供人工核对", it.createdAt, it.payload) }
            rows = (drafts + requests + archives).sortedByDescending { it.at }
            message = "${drafts.size} 条草稿 · ${requests.size} 个原请求 · ${archives.size} 份归档"
        } catch (_: Exception) { message = "本机保留记录读取失败，原内容仍保留。" }
        finally { busy = false }
    }
    LaunchedEffect(repo) { load() }
    val selectedRow = rows.firstOrNull { it.id == selected }
    BackHandler(selectedRow != null) { selected = null }
    if (selectedRow != null) {
        RetainedDetails(selectedRow, repo.scope, hub.contextId) { selected = null }
        return
    }
    Column(Modifier.fillMaxSize().padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text("保留内容核对", style = MaterialTheme.typography.titleLarge)
        Text("在这里查看本机草稿、冻结原请求、服务器回执和历史副本。旧身份或旧世代的内容需人工核对。", style = MaterialTheme.typography.bodyMedium)
        Text("登录凭据不在此页面展示。")
        if (repo.scope == "vault") Text("密码库记录仅显示密文；解密比较请使用密码库专用冲突页面。")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = { scope.launch { load() } }, enabled = !busy) { Text("重新读取本机记录") }
            if (busy) CircularProgressIndicator()
        }
        Text(message, style = MaterialTheme.typography.bodySmall)
        OutlinedTextField(query, { query = it }, label = { Text("筛选类型、路径、草稿键或身份") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        val filtered = rows.filter { query.isBlank() || listOf(it.title, it.kind, it.context, it.status).any { field -> field.contains(query.trim(), true) } }
        LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (filtered.isEmpty()) item { Text("没有符合条件的保留记录") }
            items(filtered, key = { it.id }) { row ->
                Card(Modifier.fillMaxWidth().clickable { selected = row.id }) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                        Text("${row.kind} · ${row.title}", style = MaterialTheme.typography.titleMedium)
                        Text(row.status)
                        Text(if (row.context.isNotEmpty() && row.context == hub.contextId) "当前安装身份与世代" else "旧身份或旧世代 · 只读核对", color = if (row.context == hub.contextId) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error)
                        Text(Instant.ofEpochMilli(row.at).toString(), style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
    }
}

@Composable
private fun RetainedDetails(item: RetainedEntry, scope: String, currentContext: String, back: () -> Unit) {
    var parsed by remember(item.id, item.body, item.result) { mutableStateOf<JSONObject?>(null) }
    var failed by remember(item.id) { mutableStateOf(false) }
    LaunchedEffect(item.id, item.body, item.result) {
        failed = false
        parsed = try {
            withContext(Dispatchers.Default) {
                JSONObject().put("保存内容", JSONObject(item.body)).apply {
                    if (item.result != null) put("服务器回执", JSONObject(item.result))
                }
            }
        } catch (_: Exception) { failed = true; null }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        TextButton(onClick = back) { Text("返回保留记录") }
        Text(item.title, style = MaterialTheme.typography.titleLarge)
        Text(item.status)
        Text(if (item.context.isNotEmpty() && item.context == currentContext) "此记录属于当前安装身份与数据世代。" else "此记录来自旧接入。仅供人工核对，不能在当前上下文自动重放。", color = MaterialTheme.colorScheme.error)
        if (item.context.isNotEmpty()) SelectionContainer { Text("身份与世代：${item.context}", style = MaterialTheme.typography.bodySmall) }
        Text("保存时间：${Instant.ofEpochMilli(item.at)}", style = MaterialTheme.typography.bodySmall)
        Text("以下字段只读，查看不会修改草稿、创建新请求或提交业务。")
        if (scope == "vault") Text("密文保持原样；这里不输入主密码，也不解密。")
        HorizontalDivider()
        if (failed) Text("记录无法按 JSON 解析。为避免意外显示认证材料，此处保留原记录并只展示元数据。")
        else if (parsed == null) CircularProgressIndicator()
        else JsonRetentionNode("记录", parsed, item.id, initialExpanded = true)
    }
}

@Composable
private fun JsonRetentionNode(label: String, value: Any?, path: String, initialExpanded: Boolean = false) {
    val container = value is JSONObject || value is JSONArray
    if (!container) {
        val text = if (value == null || value === JSONObject.NULL) "null" else value.toString()
        var page by remember(path, text) { mutableStateOf(0) }
        val size = 1600; val count = maxOf(1, (text.length + size - 1) / size)
        Text(label, style = MaterialTheme.typography.labelLarge)
        SelectionContainer { Text(text.substring(page * size, minOf(text.length, (page + 1) * size)), style = MaterialTheme.typography.bodySmall) }
        if (count > 1) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = { page-- }, enabled = page > 0) { Text("上一段") }
            Text("${page + 1}/$count")
            TextButton(onClick = { page++ }, enabled = page + 1 < count) { Text("下一段") }
        }
        return
    }
    var expanded by remember(path) { mutableStateOf(initialExpanded) }
    var page by remember(path) { mutableStateOf(0) }
    val children = remember(value) { retentionChildren(value) }
    val size = 25; val count = maxOf(1, (children.size + size - 1) / size)
    TextButton(onClick = { expanded = !expanded }) { Text("${if (expanded) "收起" else "展开"} $label · ${children.size} 项") }
    if (expanded) Column(Modifier.padding(start = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        children.drop(page * size).take(size).forEach { (key, child) ->
            androidx.compose.runtime.key("$path/$key") { JsonRetentionNode(key, child, "$path/$key") }
        }
        if (children.isEmpty()) Text("无可显示字段", style = MaterialTheme.typography.bodySmall)
        if (count > 1) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = { page-- }, enabled = page > 0) { Text("上一页字段") }
            Text("${page + 1}/$count")
            TextButton(onClick = { page++ }, enabled = page + 1 < count) { Text("下一页字段") }
        }
    }
}
