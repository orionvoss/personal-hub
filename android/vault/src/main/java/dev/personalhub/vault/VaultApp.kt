package dev.personalhub.vault

import android.app.Activity
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import android.os.PersistableBundle
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.personalhub.shared.HubRepository
import org.json.JSONObject
import kotlinx.coroutines.delay

private tailrec fun Context.activity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.activity()
    else -> null
}

@Composable
fun VaultApp(repo: HubRepository) {
    val model: VaultViewModel = viewModel(factory = object : ViewModelProvider.Factory {
        @Suppress("UNCHECKED_CAST") override fun <T : ViewModel> create(modelClass: Class<T>): T = VaultViewModel(repo) as T
    })
    val state by model.state.collectAsState()
    val hub by repo.state.collectAsState()
    val owner = LocalLifecycleOwner.current
    val context = LocalContext.current
    var password by remember { mutableStateOf("") }
    var confirmation by remember { mutableStateOf("") }
    var changePassword by remember { mutableStateOf(false) }
    var conflictRewrap by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    var confirmDraftDelete by remember { mutableStateOf<String?>(null) }
    var leaveEditor by remember { mutableStateOf(false) }
    DisposableEffect(owner, model) {
        val window = context.activity()?.window
        window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_STOP -> {
                    password = ""; confirmation = ""; changePassword = false; conflictRewrap = false
                    confirmDelete = false; leaveEditor = false; model.visible(false)
                }
                Lifecycle.Event.ON_START -> model.visible(true)
                else -> Unit
            }
        }
        owner.lifecycle.addObserver(observer)
        onDispose { owner.lifecycle.removeObserver(observer); model.lock(); window?.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
    }
    LaunchedEffect(state.unlocked, state.header?.optLong("version")) {
        password = ""; confirmation = ""
        if (!state.unlocked) { changePassword = false; conflictRewrap = false }
    }
    LaunchedEffect(password, confirmation) {
        if (password.isNotEmpty() || confirmation.isNotEmpty()) { delay(300000); password = ""; confirmation = "" }
    }
    BackHandler(state.editor != null || state.conflict != null) {
        if (state.conflict != null) model.closeConflict() else leaveEditor = true
    }
    Column(Modifier.fillMaxWidth().imePadding().pointerInput(model) {
        awaitPointerEventScope { while (true) { awaitPointerEvent(); model.touch() } }
    }.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(if (state.unlocked) "密码库 · 已解锁" else "密码库 · 已锁定", style = MaterialTheme.typography.headlineSmall)
        Text(state.message, style = MaterialTheme.typography.bodyMedium)
        if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        Actions {
            OutlinedButton(onClick = model::sync, enabled = !state.busy && hub.connected) { Text("同步密文") }
            if (state.unlocked) OutlinedButton(onClick = { model.lock() }) { Text("立即锁定") }
            OutlinedButton(onClick = model::loadConflicts, enabled = !state.busy && hub.connected && !hub.offline) { Text("查看冲突") }
        }
        if (!state.unlocked) {
            Text("${state.count} 个条目 · ${state.draftIds.size} 个本机密文草稿")
            if (state.header == null) {
                Text("首次初始化需要联网。主密码独立于站点访问密钥，服务器无法找回。")
                SecretField(password, { password = it; model.touch() }, "设置主密码", !state.busy)
                SecretField(confirmation, { confirmation = it; model.touch() }, "确认主密码", !state.busy)
                Button(onClick = {
                    val p = password; val c = confirmation; password = ""; confirmation = ""; model.initialize(p, c)
                }, enabled = !state.busy && hub.baselineReady && hub.connected && !hub.offline && !hub.pending) { Text("初始化密码库") }
            } else {
                SecretField(password, { password = it; model.touch() }, "主密码", !state.busy)
                Button(onClick = { val p = password; password = ""; model.unlock(p) }, enabled = !state.busy && password.isNotEmpty()) { Text("在本机解锁") }
                if (hub.offline) Text("正在使用离线密文副本，登录状态尚未在线核对。")
            }
        } else if (state.editor != null) {
            Editor(state.editor!!, state.busy, hub.connected && hub.baselineReady && !hub.offline && !hub.pending,
                model, onClose = { leaveEditor = true }, onDelete = { confirmDelete = true })
        } else if (state.conflict == null) {
            Actions {
                Button(onClick = model::newEntry, enabled = !state.busy) { Text("新建条目") }
                OutlinedButton(onClick = { changePassword = true; conflictRewrap = false }, enabled = !state.busy && hub.connected && !hub.offline && !hub.pending) { Text("修改主密码") }
            }
            OutlinedTextField(state.search, model::search, label = { Text("搜索标题、用户名、网址、备注和标签") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
            OutlinedTextField(state.tag, model::tag, label = { Text("按完整标签筛选") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
            val query = state.search.trim()
            val entries = state.entries.filter { row ->
                val plain = row.plain
                if (plain == null) query.isEmpty() && state.tag.isEmpty() else {
                    val tags = plain.getJSONArray("tags").let { a -> (0 until a.length()).map(a::getString) }
                    val matchText = listOf("title", "username", "url", "note").any { plain.getString(it).contains(query, true) } || tags.any { it.contains(query, true) }
                    matchText && (state.tag.isEmpty() || state.tag in tags)
                }
            }
            if (entries.isEmpty()) Text("没有符合条件的条目")
            entries.forEach { row ->
                Card(Modifier.fillMaxWidth().clickable(enabled = !state.busy && !row.damaged) { model.edit(row) }) {
                    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(row.plain?.getString("title") ?: "无法认证解密的条目", style = MaterialTheme.typography.titleMedium)
                        Text(row.plain?.getString("username") ?: "请保留密文并核对备份")
                        if (row.plain != null && row.plain.getString("url").isNotEmpty()) Text(row.plain.getString("url"), style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
            if (state.draftIds.isNotEmpty()) {
                HorizontalDivider(); Text("本机加密草稿", style = MaterialTheme.typography.titleMedium)
                state.draftIds.forEach { id ->
                    Actions {
                        OutlinedButton(onClick = { model.restoreDraft(id) }, enabled = !state.busy) { Text("恢复 · ${id.take(8)}") }
                        TextButton(onClick = { confirmDraftDelete = id }, enabled = !state.busy) { Text("删除草稿") }
                    }
                }
            }
        }
        if (state.conflict != null) ConflictView(state, model, onRewrap = { changePassword = true; conflictRewrap = true })
        else if (state.conflicts.isNotEmpty()) {
            HorizontalDivider(); Text("待处理的密文冲突", style = MaterialTheme.typography.titleMedium)
            state.conflicts.forEach { conflict ->
                OutlinedButton(onClick = { model.openConflict(conflict.getString("id")) }, enabled = !state.busy) {
                    Text(if (conflict.getString("entity_id") == "vault-header") "主密码变更冲突" else "条目冲突 · ${conflict.getString("entity_id").take(8)}")
                }
            }
        }
        Text("离开页面或进入后台即锁定；五分钟无操作也会锁定。只有已完成加密的草稿可恢复。", style = MaterialTheme.typography.bodySmall)
    }
    if (changePassword) PasswordChangeDialog(state.busy, conflictRewrap,
        onDismiss = { changePassword = false }, touch = model::touch, onSubmit = { old, next, confirmation ->
            changePassword = false; model.changePassword(old, next, confirmation, conflictRewrap)
        })
    if (confirmDelete) AlertDialog(onDismissRequest = { confirmDelete = false }, title = { Text("删除这个条目？") },
        text = { Text("服务器会保留删除历史。若与其他端修改冲突，须明确核对，原条目 ID 不会复活。") },
        confirmButton = { TextButton(onClick = { confirmDelete = false; model.deleteEntry() }) { Text("确认删除") } },
        dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("取消") } })
    if (confirmDraftDelete != null) AlertDialog(onDismissRequest = { confirmDraftDelete = null }, title = { Text("删除本机密文草稿？") },
        text = { Text("只删除这条本机草稿，不删除服务器条目或待核对请求。") },
        confirmButton = { TextButton(onClick = { confirmDraftDelete?.let(model::deleteDraft); confirmDraftDelete = null }) { Text("删除草稿") } },
        dismissButton = { TextButton(onClick = { confirmDraftDelete = null }) { Text("取消") } })
    if (leaveEditor) AlertDialog(onDismissRequest = { leaveEditor = false }, title = { Text("离开编辑？") },
        text = { Text("可以先保存密文草稿。字段无效时无法加密保存，关闭编辑会清除尚未保存的修改。") },
        confirmButton = { TextButton(onClick = { leaveEditor = false; model.closeEditor() }) { Text("加密保存并返回") } },
        dismissButton = { TextButton(onClick = { leaveEditor = false; model.discardUnsaved() }) { Text("关闭编辑") } })
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun Actions(content: @Composable () -> Unit) = FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) { content() }

@Composable
private fun SecretField(value: String, changed: (String) -> Unit, label: String, enabled: Boolean = true) {
    OutlinedTextField(value, changed, modifier = Modifier.fillMaxWidth(), label = { Text(label) },
        enabled = enabled, singleLine = true, visualTransformation = PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password))
}

@Composable
private fun Editor(editor: VaultEditor, busy: Boolean, writable: Boolean, model: VaultViewModel, onClose: () -> Unit, onDelete: () -> Unit) {
    val context = LocalContext.current
    var reveal by remember(editor.id) { mutableStateOf(false) }
    var generatorLength by remember(editor.id) { mutableStateOf("24") }
    var copied by remember(editor.id) { mutableStateOf(false) }
    Text(if (editor.base == null) "新条目" else "编辑条目", style = MaterialTheme.typography.titleLarge)
    Text(if (editor.savedRevision == editor.editRevision) "当前修改已加密保存到本机" else "当前修改尚未完成加密保存", style = MaterialTheme.typography.bodySmall)
    listOf("title" to "标题", "username" to "用户名", "password" to "密码", "url" to "网址", "note" to "备注", "tags" to "标签，用英文逗号分隔", "links" to "关联，每行 类型:ID").forEach { (field, label) ->
        OutlinedTextField(editor.fields.getValue(field), { copied = false; model.field(field, it) }, modifier = Modifier.fillMaxWidth(), label = { Text(label) },
            enabled = !busy, singleLine = field !in setOf("note", "links"), minLines = if (field == "note") 3 else 1,
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = if (field == "password") KeyboardType.Password else if (field == "url") KeyboardType.Uri else KeyboardType.Text),
            visualTransformation = if (field == "password" && !reveal) PasswordVisualTransformation() else VisualTransformation.None)
        if (field == "password") {
            Actions {
                TextButton(onClick = { model.touch(); reveal = !reveal }) { Text(if (reveal) "遮蔽密码" else "显示密码") }
                TextButton(onClick = {
                    model.touch()
                    val clip = ClipData.newPlainText("密码", editor.fields.getValue("password"))
                    if (Build.VERSION.SDK_INT >= 33) clip.description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
                    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(clip); copied = true
                }) { Text(if (copied) "已复制" else "复制密码") }
            }
            OutlinedTextField(generatorLength, { generatorLength = it }, label = { Text("生成长度（12–128）") }, modifier = Modifier.fillMaxWidth(), singleLine = true, enabled = !busy, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number))
            OutlinedButton(onClick = { model.generate(generatorLength.toIntOrNull() ?: 0) }, enabled = !busy) { Text("生成并填入密码") }
        }
    }
    Text("关联类型：todo、event、project、finance、material、mail。关联也保存在密文中。", style = MaterialTheme.typography.bodySmall)
    Actions {
        Button(onClick = model::submit, enabled = !busy && writable) { Text("明确提交到服务器") }
        OutlinedButton(onClick = model::saveDraft, enabled = !busy) { Text("只保存加密草稿") }
        TextButton(onClick = onClose, enabled = !busy) { Text("返回") }
        if (editor.base != null) TextButton(onClick = onDelete, enabled = !busy && writable) { Text("删除条目") }
    }
}

@Composable
private fun PasswordChangeDialog(busy: Boolean, conflict: Boolean, onDismiss: () -> Unit, touch: () -> Unit, onSubmit: (String, String, String) -> Unit) {
    var old by remember { mutableStateOf("") }; var next by remember { mutableStateOf("") }; var confirmation by remember { mutableStateOf("") }
    LaunchedEffect(old, next, confirmation) { delay(300000); old = ""; next = ""; confirmation = ""; onDismiss() }
    AlertDialog(onDismissRequest = onDismiss, title = { Text(if (conflict) "用当前头重新设置主密码" else "修改主密码") },
        text = { Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("只重新包装同一数据密钥。此操作不能撤销已经泄露的旧密钥，也不会重写条目。")
            SecretField(old, { touch(); old = it }, "当前主密码", !busy)
            SecretField(next, { touch(); next = it }, "新主密码", !busy)
            SecretField(confirmation, { touch(); confirmation = it }, "确认新主密码", !busy)
        } },
        confirmButton = { TextButton(onClick = { onSubmit(old, next, confirmation); old = ""; next = ""; confirmation = "" }, enabled = !busy && old.isNotEmpty() && next.isNotEmpty()) { Text("确认变更") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("取消") } })
}
