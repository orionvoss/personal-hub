@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
package dev.personalhub.mail

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.personalhub.shared.HubRepository
import dev.personalhub.shared.newId
import org.json.JSONObject

internal data class MailConfirmation(val title: String, val text: String, val run: () -> Unit)

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MailApp(repo: HubRepository, authorizationReturn: Int = 0) {
    val context = LocalContext.current
    val vm: MailViewModel = viewModel(factory = MailViewModel.factory(repo, context))
    val sync by repo.state.collectAsState()
    var confirm by remember { mutableStateOf<MailConfirmation?>(null) }
    // A fresh opening is a new editing session; recreation retains its original version and fields.
    var editingAccountJson by rememberSaveable { mutableStateOf<String?>(null) }
    var accountEditorSession by rememberSaveable { mutableStateOf(newId()) }
    var handledAuthorizationReturn by rememberSaveable { mutableStateOf(0) }
    val editingAccount = editingAccountJson?.let(::JSONObject)
    val canWrite = sync.connected && sync.baselineReady && !sync.pending && !sync.offline && !vm.busy
    LaunchedEffect(sync.contextId, sync.revision) { vm.contextChanged(sync.contextId); vm.load() }
    LaunchedEffect(sync.baselineReady) { if (sync.baselineReady) vm.messages() }
    LaunchedEffect(authorizationReturn, sync.connected, vm.busy) {
        if (authorizationReturn > handledAuthorizationReturn && sync.connected && !vm.busy) {
            handledAuthorizationReturn = authorizationReturn
            vm.authorizationReturned()
        }
    }
    fun back() { when (vm.page) { "cloud" -> vm.closeCloud(); "hosted" -> vm.closeHosted(); else -> vm.page = "home" } }
    BackHandler(vm.page != "home", onBack = ::back)
    val pageState = rememberSaveableStateHolder()
    val pageKey = vm.page + when (vm.page) { "compose" -> vm.editor?.id.orEmpty(); "message" -> vm.selected?.optString("id").orEmpty(); "home" -> vm.tab; "account" -> accountEditorSession; "hosted" -> vm.hostedAccount?.getString("id").orEmpty(); else -> "" }
    pageState.SaveableStateProvider(pageKey) {
    Column(Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (vm.page != "home") TextButton(onClick = ::back) { Text("返回邮件") }
        Text(when (vm.page) { "compose" -> "写邮件"; "message" -> "邮件详情"; "account" -> "邮箱设置"; "cloud" -> "连接 cloud-mail"; "hosted" -> "自建邮箱地址"; else -> "邮件" }, style = MaterialTheme.typography.headlineMedium)
        if (vm.notice.isNotBlank()) Text(vm.notice, color = MaterialTheme.colorScheme.primary)
        if (vm.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        when (vm.page) {
            "compose" -> MailCompose(vm, canWrite) { confirm = it }
            "message" -> MailMessage(vm, canWrite) { confirm = it }
            "account" -> MailAccountEditor(vm, editingAccount, canWrite)
            "cloud" -> MailCloudAuthorization(vm, canWrite)
            "hosted" -> MailHostedAuthorization(vm, canWrite) { confirm = it }
            else -> {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf("messages" to "收件", "drafts" to "草稿", "operations" to "操作", "accounts" to "邮箱").forEach { (id, title) ->
                        FilterChip(selected = vm.tab == id, onClick = { vm.tab = id }, label = { Text(title) })
                    }
                }
                if (vm.hasDraft) Card(Modifier.fillMaxWidth()) { Column(Modifier.padding(12.dp)) { Text("有尚未提交的本机写信草稿"); TextButton(onClick = { vm.restoreDraft() }, enabled = !vm.busy) { Text("恢复写信草稿") } } }
                when (vm.tab) {
                    "accounts" -> MailAccounts(vm, canWrite, edit = { pageState.removeState("account$accountEditorSession"); editingAccountJson = it?.toString(); accountEditorSession = newId(); vm.page = "account"; vm.loadConfig() }, confirm = { confirm = it })
                    "drafts" -> {
                        Button(onClick = { vm.newDraft() }, enabled = !vm.busy) { Text("写邮件") }
                        val drafts = vm.objects("draft").filter { vm.accountId.isEmpty() || it.getJSONObject("data").getString("account_id") == vm.accountId }
                        if (drafts.isEmpty()) Text("暂无已保存的 Hub 草稿。本机草稿需要明确保存后才会出现在这里。")
                        drafts.forEach { s ->
                            val d = s.getJSONObject("data")
                            OutlinedCard(Modifier.fillMaxWidth().testTag("mail-draft-${s.getString("id")}")) { Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text(d.getString("subject").ifBlank { "无主题" }, style = MaterialTheme.typography.titleMedium)
                                Text("${vm.accountLabel(d.getString("account_id"))} · 版本 ${s.getLong("version")}")
                                Text(formatAddresses(d.getJSONArray("to")).ifBlank { "未填写收件人" }, maxLines = 2)
                                MailActions {
                                    OutlinedButton(onClick = { vm.editDraft(s) }, enabled = !vm.busy) { Text("编辑草稿") }
                                    TextButton(onClick = { confirm = MailConfirmation("删除 Hub 草稿？", "只删除这份 Hub 草稿，不会删除原邮箱草稿或已发送邮件。") { vm.deleteDraft(s) } }, enabled = canWrite) { Text("删除") }
                                }
                            } }
                        }
                    }
                    "operations" -> MailOperations(vm, canWrite) { confirm = it }
                    else -> MailMessageList(vm)
                }
            }
        }
        Spacer(Modifier.height(24.dp))
    }
    }
    confirm?.let { c -> AlertDialog(onDismissRequest = { confirm = null }, title = { Text(c.title) }, text = { Text(c.text, modifier = Modifier.verticalScroll(rememberScrollState())) }, confirmButton = { TextButton(onClick = { confirm = null; c.run() }) { Text("确认") } }, dismissButton = { TextButton(onClick = { confirm = null }) { Text("取消") } }) }
    vm.conflict?.let { current -> AlertDialog(onDismissRequest = vm::dismissConflict, title = { Text("邮件对象版本发生变化") }, text = { Column(Modifier.verticalScroll(rememberScrollState())) {
        Text("本机候选与共同旧值已保留，请到“连接与恢复”的冲突处理比较完整候选并明确决定。")
        Text("服务器版本 ${current.optLong("version")}：${current.optJSONObject("data")?.optString("subject").orEmpty()}")
        Text(vm.editor?.let { "本机候选：${it.subject}\n${it.body}" } ?: "当前操作未覆盖服务器版本。")
    } }, confirmButton = { TextButton(onClick = vm::dismissConflict) { Text("保留并稍后处理") } }) }
}

@Composable
private fun MailMessageList(vm: MailViewModel) {
    var moreFilters by rememberSaveable { mutableStateOf(false) }
    MailActions {
        MailChoice("邮箱", vm.accountId, listOf("" to "全部邮箱") + vm.accounts.map { it.getString("id") to it.getJSONObject("data").getString("label") }, !vm.busy, vm::chooseAccount)
        TextButton(onClick = { moreFilters = !moreFilters }) { Text(if (moreFilters) "收起筛选" else "更多筛选") }
    }
    if (moreFilters) {
        val folders = vm.objects("folder").filter { !it.getJSONObject("data").getBoolean("remote_missing") && (vm.accountId.isEmpty() || it.getJSONObject("data").getString("account_id") == vm.accountId) }
        MailChoice("文件夹", vm.folderId, listOf("" to "全部文件夹") + folders.map { it.getString("id") to it.getJSONObject("data").getString("display_name") }, !vm.busy, vm::chooseFolder)
        MailActions {
            FilterChip(selected = vm.onlyUnread, onClick = { vm.filterUnread(!vm.onlyUnread) }, label = { Text("仅未读") })
            FilterChip(selected = vm.archived, onClick = { vm.filterArchived(!vm.archived) }, label = { Text("Hub 已归档") })
        }
    } else if (vm.onlyUnread || vm.archived || vm.folderId.isNotEmpty()) {
        Text(listOfNotNull(if (vm.folderId.isNotEmpty()) "指定文件夹" else null, if (vm.onlyUnread) "仅未读" else null, if (vm.archived) "Hub 已归档" else null).joinToString(" · ", "当前筛选："), style = MaterialTheme.typography.labelMedium)
    }
    MailField("查找主题、地址、正文或标签", vm.query, !vm.busy, change = vm::changeQuery)
    MailActions {
        Button(onClick = { vm.messages() }, enabled = !vm.busy) { Text("查找 / 刷新") }
        OutlinedButton(onClick = { vm.newDraft() }, enabled = !vm.busy) { Text("写邮件") }
    }
    if (vm.listChanged) Text("筛选或邮件已变化，点击查找 / 刷新重新开始。", color = MaterialTheme.colorScheme.primary)
    Text(if (vm.offlineList) "离线副本 · 最新优先" else "服务器查询 · 最新优先", style = MaterialTheme.typography.labelMedium)
    vm.messageRows.forEach { s ->
        val d = s.getJSONObject("data"); val t = messageTime(d, vm.account(d.getString("account_id")))
        OutlinedCard(onClick = { vm.openMessage(s) }, modifier = Modifier.fillMaxWidth().testTag("mail-message-${s.getString("id")}"), enabled = !vm.busy) { Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
            Text((if (!d.getBoolean("is_read")) "● " else "") + d.getString("subject").ifBlank { "无主题" }, style = MaterialTheme.typography.titleMedium)
            Text(d.optJSONObject("from")?.optString("address") ?: "未知发件人")
            Text("${t.label} ${displayMailTime(t.source)}", style = MaterialTheme.typography.bodySmall)
            Text(vm.accountLabel(d.getString("account_id")) + if (d.getBoolean("remote_missing")) " · 来源已缺失，保留副本" else "", style = MaterialTheme.typography.bodySmall)
            if (!d.getBoolean("content_complete")) Text("部分内容尚未取得", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
        } }
    }
    if (vm.messageRows.isEmpty()) Text("暂无匹配邮件。新连接需在邮箱页明确同步原邮箱。")
    if (vm.next != null || vm.localMore) OutlinedButton(onClick = { vm.messages(true) }, enabled = !vm.busy && !vm.listChanged) { Text("更多邮件") }
    Text("本人发件优先发送时间，其余优先收件时间；缺失时回退另一时间，同一时点按邮件身份排序。来源仅给别名时可能仍按收件规则。", style = MaterialTheme.typography.bodySmall)
}

@Composable
internal fun MailField(label: String, value: String, enabled: Boolean = true, lines: Int = 1, change: (String) -> Unit) {
    OutlinedTextField(value = value, onValueChange = change, label = { Text(label) }, modifier = Modifier.fillMaxWidth(), enabled = enabled, minLines = lines, maxLines = if (lines == 1) 1 else 12, singleLine = lines == 1)
}
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun MailActions(content: @Composable FlowRowScope.() -> Unit) { FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp), content = content) }
@Composable
internal fun MailChoice(label: String, value: String, options: List<Pair<String, String>>, enabled: Boolean = true, change: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick = { open = true }, enabled = enabled) { Text("$label：${options.firstOrNull { it.first == value }?.second ?: "请选择"}") }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) { options.forEach { (id, title) -> DropdownMenuItem(text = { Text(title) }, onClick = { open = false; change(id) }) } }
    }
}
