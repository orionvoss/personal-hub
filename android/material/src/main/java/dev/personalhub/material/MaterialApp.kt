package dev.personalhub.material

import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.personalhub.shared.HubRepository
import kotlinx.coroutines.launch
import org.json.JSONObject

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MaterialApp(repo: HubRepository) {
    val context = LocalContext.current
    val vm: MaterialViewModel = viewModel(factory = MaterialViewModel.factory(repo, context))
    val sync by repo.state.collectAsState()
    val scope = rememberCoroutineScope()
    var delete by remember { mutableStateOf(false) }
    var discard by remember { mutableStateOf(false) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { it?.let(vm::chooseFile) }
    val exporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { it?.let(vm::export) }
    LaunchedEffect(sync.contextId, sync.revision) { vm.contextChanged(sync.contextId); vm.load() }
    BackHandler(vm.page != "list") { vm.page = "list" }
    val pageState = rememberSaveableStateHolder()
    val pageKey = vm.page + when (vm.page) { "edit" -> vm.editor?.id.orEmpty(); "detail" -> vm.selected?.optString("id").orEmpty(); else -> "" }
    pageState.SaveableStateProvider(pageKey) {
    Column(Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (vm.page != "list") TextButton(onClick = { vm.page = "list" }) { Text("返回资料列表") }
        Text(when (vm.page) { "edit" -> "${if (vm.editor?.version == 0L) "新建" else "编辑"}${materialKinds[vm.editor?.kind] ?: "资料"}"; "detail" -> "资料详情"; else -> "资料" }, style = MaterialTheme.typography.headlineMedium)
        if (vm.notice.isNotEmpty()) Text(vm.notice, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
        if (vm.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        when (vm.page) {
            "edit" -> vm.editor?.let { value ->
                Text(if (vm.draftSaved) "本机草稿 · 服务器原版本 ${value.version}" else "正在保存本机草稿…", style = MaterialTheme.typography.labelMedium)
                MaterialField("标题", value.title, vm.busy) { vm.change(value.copy(title = it)) }
                if (value.kind == "bookmark") MaterialField("网址", value.url, vm.busy) { vm.change(value.copy(url = it)) }
                if (value.kind == "file") {
                    val f = value.file?.let(::JSONObject)
                    Text(f?.let { "${it.getString("filename")} · ${it.getLong("bytes")} 字节\n${if (value.staged != null) "仅在本机，待上传" else "内容已上传，元数据待保存"}" } ?: "尚未选择文件")
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(onClick = { picker.launch(arrayOf("*/*")) }, enabled = !vm.busy) { Text("选择文件") }
                        if (value.staged != null) Button(onClick = { vm.uploadFile() }, enabled = !vm.busy && sync.connected && sync.baselineReady && !sync.pending) { Text("上传文件") }
                    }
                    if (f != null) {
                        MaterialField("下载文件名", f.getString("filename"), vm.busy) { name -> vm.change(value.copy(file = JSONObject(f.toString()).put("filename", name).toString())) }
                        MaterialField("文件类型说明", f.getString("content_type"), vm.busy) { type -> vm.change(value.copy(file = JSONObject(f.toString()).put("content_type", type).toString())) }
                    }
                }
                MaterialField(if (value.kind == "note") "正文" else "备注", value.content, vm.busy, 6) { vm.change(value.copy(content = it)) }
                var more by rememberSaveable(value.id) { mutableStateOf(false) }
                TextButton(onClick = { more = !more }) { Text(if (more) "收起分类、标签和关联" else "分类、标签和关联") }
                if (more) {
                    MaterialField("分类", value.collection, vm.busy) { vm.change(value.copy(collection = it)) }
                    MaterialField("标签（每行一个）", value.tags, vm.busy, 2) { vm.change(value.copy(tags = it)) }
                    MaterialField("关联（每行 类型:对象ID）", value.links, vm.busy, 2) { vm.change(value.copy(links = it)) }
                    Text("关联类型：todo / project / event / finance / mail / material。只保留引用，目标暂时不可用也可保存。", style = MaterialTheme.typography.bodySmall)
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = { vm.save() }, enabled = !vm.busy && sync.connected && sync.baselineReady && !sync.pending) { Text("保存到服务器") }
                    OutlinedButton(onClick = { vm.saveLocal() }, enabled = !vm.busy) { Text("保存到本机") }
                    TextButton(onClick = { discard = true }, enabled = !vm.busy) { Text("丢弃本机草稿") }
                }
            }
            "detail" -> vm.selected?.let { s ->
                val d = s.getJSONObject("data")
                Text(d.getString("title"), style = MaterialTheme.typography.headlineSmall)
                Text("${materialKinds[s.getString("kind")]} · ${d.getString("collection").ifEmpty { "未分类" }} · 版本 ${s.getLong("version")}")
                Text(d.getJSONArray("tags").strings().joinToString(" ") { "#$it" })
                SelectionContainer { Text(d.getString("content").ifEmpty { "暂无正文或备注" }) }
                if (!d.isNull("url")) {
                    SelectionContainer { Text(d.getString("url")) }
                    OutlinedButton(onClick = { runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, android.net.Uri.parse(d.getString("url")))) }.onFailure { vm.showMessage("无法打开此网址。") } }) { Text("打开书签") }
                }
                d.optJSONObject("file")?.let { f ->
                    Text("${f.getString("filename")} · ${f.getLong("bytes")} 字节\n${f.getString("content_type")}")
                    Text("文件按需下载；离线时只能使用已经下载且校验通过的副本。", style = MaterialTheme.typography.bodySmall)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(onClick = { exporter.launch(f.getString("filename")) }, enabled = !vm.busy) { Text("下载 / 导出文件") }
                        OutlinedButton(onClick = { scope.launch {
                            try {
                                val file = vm.downloaded()
                                val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
                                context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("application/octet-stream").putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION), "分享资料文件"))
                            } catch (e: Exception) { vm.showMessage(e.message ?: "文件分享未完成。") }
                        } }, enabled = !vm.busy) { Text("分享文件") }
                    }
                }
                val links = d.getJSONArray("links").objects()
                if (links.isNotEmpty()) {
                    Text("关联", style = MaterialTheme.typography.titleMedium)
                    links.forEach { Text("${it.getString("kind")}:${it.getString("id")}", style = MaterialTheme.typography.bodySmall) }
                    TextButton(onClick = { vm.resolveReferences() }, enabled = !vm.busy && sync.connected) { Text("查看关联摘要") }
                    vm.refs.forEach { Text(it) }
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = { vm.edit(s) }, enabled = !vm.busy) { Text("编辑资料") }
                    TextButton(onClick = { delete = true }, enabled = !vm.busy && sync.connected && sync.baselineReady && !sync.pending) { Text("删除资料") }
                }
            }
            else -> {
                if (vm.hasDraft) Card(Modifier.fillMaxWidth()) { Column(Modifier.padding(12.dp)) { Text("有尚未提交的本机草稿"); TextButton(onClick = { vm.restore() }) { Text("恢复草稿") } } }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) { materialKinds.forEach { (kind, label) -> OutlinedButton(onClick = { vm.newEntry(kind) }, enabled = !vm.busy) { Text("新建$label") } } }
                var query by rememberSaveable { mutableStateOf("") }
                var kind by rememberSaveable { mutableStateOf("") }
                var collection by rememberSaveable { mutableStateOf("") }
                var tag by rememberSaveable { mutableStateOf("") }
                var count by rememberSaveable { mutableIntStateOf(25) }
                MaterialField("搜索标题、正文、标签或文件名", query, vm.busy) { query = it; count = 25 }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(selected = kind.isEmpty(), onClick = { kind = ""; count = 25 }, label = { Text("全部") })
                    materialKinds.forEach { (key, label) -> FilterChip(selected = kind == key, onClick = { kind = key; count = 25 }, label = { Text(label) }) }
                }
                var filters by rememberSaveable { mutableStateOf(false) }
                TextButton(onClick = { filters = !filters }) { Text("分类与标签筛选") }
                if (filters) {
                    MaterialField("分类（精确匹配，留空为全部）", collection, vm.busy) { collection = it; count = 25 }
                    MaterialField("标签（精确匹配）", tag, vm.busy) { tag = it; count = 25 }
                }
                val matches = filterMaterials(vm.rows, kind, query, collection, tag)
                Text("${matches.size} 项 · ${if (sync.baselineReady) "完整模块副本" else "正在建立基线，结果尚不完整"}${if (sync.offline) " · 离线" else ""}", style = MaterialTheme.typography.labelMedium)
                matches.take(count).forEach { s ->
                    val d = s.getJSONObject("data")
                    OutlinedCard(onClick = { vm.open(s) }, modifier = Modifier.fillMaxWidth()) { Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(d.getString("title"), style = MaterialTheme.typography.titleMedium)
                        Text("${materialKinds[s.getString("kind")]} · ${d.getString("collection").ifBlank { "未分类" }}", style = MaterialTheme.typography.bodySmall)
                        if (d.getString("content").isNotEmpty()) Text(d.getString("content"), maxLines = 2)
                    } }
                }
                if (matches.isEmpty()) Text("暂无匹配资料。可以新建笔记、文件或书签。")
                if (matches.size > count) OutlinedButton(onClick = { count += 25 }) { Text("更多资料") }
            }
        }
        Spacer(Modifier.height(24.dp))
    }
    }
    if (delete) AlertDialog(onDismissRequest = { delete = false }, title = { Text("删除这项资料？") }, text = { Text("保存过的版本和文件历史仍保留，独立本机草稿不会删除。") }, confirmButton = { TextButton(onClick = { delete = false; vm.delete() }) { Text("删除") } }, dismissButton = { TextButton(onClick = { delete = false }) { Text("取消") } })
    if (discard) AlertDialog(onDismissRequest = { discard = false }, title = { Text("丢弃本机草稿？") }, text = { Text("只删除当前尚未提交的编辑，不会修改服务器资料。") }, confirmButton = { TextButton(onClick = { discard = false; vm.discard() }) { Text("丢弃") } }, dismissButton = { TextButton(onClick = { discard = false }) { Text("保留") } })
    vm.conflict?.let { current -> AlertDialog(onDismissRequest = vm::dismissConflict, title = { Text("资料版本发生变化") }, text = {
        Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("本机候选与共同旧值已保留。请到“连接与恢复”的冲突处理比较完整候选并明确决定；不会自动合并字段。")
            Text("原版本：${vm.editor?.original?.let(::JSONObject)?.optJSONObject("data")?.optString("content") ?: "新建"}")
            Text("本机候选：${vm.editor?.title}\n${vm.editor?.content}")
            Text("服务器版本 ${current.optLong("version")}：${current.optJSONObject("data")?.optString("title")}\n${current.optJSONObject("data")?.optString("content") ?: "已删除"}")
        }
    }, confirmButton = { TextButton(onClick = vm::dismissConflict) { Text("保留并稍后处理") } }) }
}

@Composable
internal fun MaterialField(label: String, value: String, busy: Boolean, lines: Int = 1, change: (String) -> Unit) {
    OutlinedTextField(value = value, onValueChange = change, label = { Text(label) }, enabled = !busy, modifier = Modifier.fillMaxWidth(), minLines = lines, maxLines = if (lines == 1) 1 else 12, singleLine = lines == 1)
}
