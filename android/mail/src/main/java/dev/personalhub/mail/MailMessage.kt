@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
package dev.personalhub.mail

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import dev.personalhub.shared.json
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.io.File
import java.net.URLEncoder

@Composable
internal fun MailMessage(vm: MailViewModel, canWrite: Boolean, confirm: (MailConfirmation) -> Unit) {
    val s = vm.selected ?: return
    val d = s.getJSONObject("data")
    val id = s.getString("id")
    val accountId = d.getString("account_id")
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var exportFile by remember { mutableStateOf<File?>(null) }
    val exporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        if (uri != null) exportFile?.let { file -> vm.work { vm.files.export(file, uri); vm.showMessage("文件已导出。") } }
    }
    fun download(hash: String, bytes: Long, name: String, share: Boolean = false) {
        vm.work {
            val file = vm.files.download(hash, bytes, name)
            if (share) {
                val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
                context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("application/octet-stream").putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION), "分享邮件文件"))
            } else { exportFile = file; exporter.launch(name) }
        }
    }
    Text(d.getString("subject").ifBlank { "无主题" }, style = MaterialTheme.typography.headlineSmall)
    SelectionContainer { Text("发件：${d.optJSONObject("from")?.let { if (it.getString("name").isEmpty()) it.getString("address") else "${it.getString("name")} <${it.getString("address")}>" } ?: "未知"}\n收件：${formatAddresses(d.getJSONArray("to"))}\n抄送：${formatAddresses(d.getJSONArray("cc"))}") }
    d.optJSONArray("bcc")?.takeIf { it.length() > 0 }?.let { bcc -> SelectionContainer { Text("密送（来源实际提供）：${formatAddresses(bcc)}") } }
    Text("收件时间：${displayMailTime(d.nullString("received_at"))}\n发送时间：${displayMailTime(d.nullString("sent_at"))}", style = MaterialTheme.typography.bodySmall)
    Text("${vm.accountLabel(accountId)} · 版本 ${s.getLong("version")}${if (d.getBoolean("remote_missing")) " · 来源缺失，保留已取得副本" else ""}", style = MaterialTheme.typography.labelMedium)
    val folders = vm.objects("folder").associateBy { it.getString("id") }
    val folderNames = d.getJSONArray("folder_ids").strings().mapNotNull { folders[it]?.getJSONObject("data")?.getString("display_name") }
    if (folderNames.isNotEmpty()) Text("${if (vm.isGmail(accountId)) "Gmail 标签" else "文件夹"}：${folderNames.joinToString("、")}", style = MaterialTheme.typography.bodySmall)
    d.nullString("thread_id")?.let { thread ->
        var showThread by rememberSaveable(id) { mutableStateOf(false) }
        val related = orderMessages(vm.objects("message").filter { val other = it.getJSONObject("data"); other.getString("account_id") == accountId && other.nullString("thread_id") == thread }, vm.accounts)
        TextButton(onClick = { showThread = !showThread }) { Text(if (showThread) "收起同一会话" else "同一会话（已同步 ${related.size} 封）") }
        if (showThread) related.forEach { item ->
            val other = item.getJSONObject("data")
            OutlinedButton(onClick = { vm.openMessage(item) }, enabled = !vm.busy && item.getString("id") != id) {
                Text(other.getString("subject").ifBlank { "无主题" } + " · " + displayMailTime(messageTime(other, vm.account(accountId)).source))
            }
        }
    }
    if (!d.getBoolean("content_complete")) Text("部分正文或附件尚未取得：${d.nullString("content_error")?.let(::mailErrorText) ?: "可同步原邮箱后核对"}", color = MaterialTheme.colorScheme.error)
    if (vm.content == null) Text("正文尚未载入，离线时仅能读取版本匹配的已缓存正文。") else {
        val text = vm.plainBody()
        var shown by rememberSaveable(id) { mutableIntStateOf(20000) }
        SelectionContainer { Text(text.take(shown).ifBlank { "空正文" }) }
        if (text.length > shown) TextButton(onClick = { shown += 20000 }) { Text("继续显示正文（剩余 ${text.length - shown} 字符）") }
        if (vm.content?.optString("html")?.isNotEmpty() == true) OutlinedButton(onClick = { vm.work {
            exportFile = vm.files.textFile(vm.content!!.getString("html"), "original.html"); exporter.launch("original.html")
        } }, enabled = !vm.busy) { Text("导出原 HTML") }
    }
    Text("正文以原生纯文本展示，不自动加载远程图片。", style = MaterialTheme.typography.bodySmall)
    val attachments = d.getJSONArray("attachments").objects()
    if (attachments.isNotEmpty()) Text("附件", style = MaterialTheme.typography.titleMedium)
    attachments.forEach { f ->
        Text("${f.getString("name")} · ${f.getLong("byte_length")} 字节 · ${if (f.getBoolean("complete")) "服务端副本已保存" else "内容尚未取得"}")
        MailActions {
            if (!f.isNull("blob") && f.getBoolean("complete")) {
                OutlinedButton(onClick = { download(f.getString("blob"), f.getLong("byte_length"), f.getString("name")) }, enabled = !vm.busy) { Text("下载 / 导出") }
                TextButton(onClick = { download(f.getString("blob"), f.getLong("byte_length"), f.getString("name"), true) }, enabled = !vm.busy) { Text("分享") }
            }
            if (!f.isNull("reference_url")) TextButton(onClick = { runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(f.getString("reference_url")))) }.onFailure { vm.showMessage("无法打开引用链接。") } }) { Text("打开外部引用") }
        }
    }
    MailActions {
        d.optJSONObject("mime")?.let { f -> OutlinedButton(onClick = { download(f.getString("hash"), f.getLong("bytes"), "message.eml") }, enabled = !vm.busy) { Text("导出原始 MIME") } }
        d.optJSONObject("raw")?.let { f -> TextButton(onClick = { download(f.getString("hash"), f.getLong("bytes"), "source.json") }, enabled = !vm.busy) { Text("导出来源 JSON") } }
    }
    if (vm.isCloud(accountId)) Text("此 cloud-mail 来源不提供原始 MIME；已保存来源 JSON 与可取得的内容。", style = MaterialTheme.typography.bodySmall)
    MailActions {
        Button(onClick = { vm.reply("reply") }, enabled = !vm.busy) { Text("回复") }
        if (!vm.isCloud(accountId)) OutlinedButton(onClick = { vm.reply("reply_all") }, enabled = !vm.busy) { Text("回复全部") }
        OutlinedButton(onClick = { vm.reply("forward") }, enabled = !vm.busy) { Text("转发") }
    }
    MailActions {
        if (!d.getBoolean("is_read") || !vm.isCloud(accountId)) OutlinedButton(onClick = { confirm(MailConfirmation("修改原邮箱已读状态？", "将明确${if (d.getBoolean("is_read")) "标为未读" else "标为已读"}，此操作会写回来源邮箱。") { vm.queue(accountId, json("type" to "set_read", "message_id" to id, "source_version" to s.getLong("version"), "is_read" to !d.getBoolean("is_read"))) }) }, enabled = canWrite && !d.getBoolean("remote_missing")) { Text(if (d.getBoolean("is_read")) "标为未读" else "标为已读") }
        TextButton(onClick = { confirm(MailConfirmation("删除原邮箱邮件？", when { vm.isCloud(accountId) -> "将在原邮箱标记删除，Hub 保留已经取得的副本。"; vm.isGmail(accountId) -> "将邮件移入 Gmail 垃圾箱，遵循 Gmail 的保留规则；Hub 保留已经取得的副本。"; else -> "将邮件移入原邮箱的已删除文件夹，Hub 保留副本。" }) { vm.queue(accountId, json("type" to "delete", "message_id" to id, "source_version" to s.getLong("version"))) }) }, enabled = canWrite && !d.getBoolean("remote_missing")) { Text("删除原邮箱邮件") }
    }
    if (!vm.isCloud(accountId)) {
        var folder by rememberSaveable(id) { mutableStateOf("") }
        val choices = vm.objects("folder").filter { val f = it.getJSONObject("data"); f.getString("account_id") == accountId && !f.getBoolean("remote_missing") && (!vm.isGmail(accountId) || gmailCanChooseDestination(f.getString("remote_id"))) }.map { it.getString("id") to it.getJSONObject("data").getString("display_name") }
        MailChoice(if (vm.isGmail(accountId)) "Gmail 标签 / 位置" else "移动至文件夹", folder, choices, canWrite) { folder = it }
        val destination = folders[folder]?.getJSONObject("data")
        val description = if (vm.isGmail(accountId)) gmailDestinationDescription(destination?.getString("remote_id").orEmpty()) else "将邮件移动到所选文件夹。"
        if (vm.isGmail(accountId)) Text(description, style = MaterialTheme.typography.bodySmall)
        OutlinedButton(onClick = { confirm(MailConfirmation(if (vm.isGmail(accountId)) "更改 Gmail 标签 / 位置？" else "移动原邮箱邮件？", "目标：${choices.firstOrNull { it.first == folder }?.second}\n$description") { vm.queue(accountId, json("type" to "move", "message_id" to id, "source_version" to s.getLong("version"), "folder_id" to folder)) }) }, enabled = canWrite && folder.isNotEmpty() && !d.getBoolean("remote_missing")) { Text(if (vm.isGmail(accountId)) "明确更改标签 / 位置" else "明确移动") }
    }
    MailOrganization(vm, s, canWrite)
}

@Composable
private fun MailOrganization(vm: MailViewModel, snapshot: JSONObject, canWrite: Boolean) {
    val id = snapshot.getString("id")
    val initial = snapshot.getJSONObject("data").getJSONObject("local")
    val scope = rememberCoroutineScope()
    var open by rememberSaveable(id) { mutableStateOf(false) }
    var loaded by rememberSaveable(id) { mutableStateOf(false) }
    var base by rememberSaveable(id) { mutableStateOf(snapshot.toString()) }
    val originalContext = rememberSaveable(id) { vm.repo.state.value.contextId }
    var tags by rememberSaveable(id) { mutableStateOf(initial.getJSONArray("tags").strings().joinToString("\n")) }
    var links by rememberSaveable(id) { mutableStateOf(initial.getJSONArray("links").objects().joinToString("\n") { "${it.getString("kind")}:${it.getString("id")}" }) }
    var archived by rememberSaveable(id) { mutableStateOf(initial.getBoolean("archived")) }
    var status by remember(id) { mutableStateOf("") }
    var summaries by remember(id) { mutableStateOf<List<String>>(emptyList()) }
    val key = "mail.organize.$id"
    LaunchedEffect(id) {
        if (!loaded) vm.repo.draft(key)?.let { stored -> base = stored.getString("base"); tags = stored.getString("tags"); links = stored.getString("links"); archived = stored.getBoolean("archived"); status = "已恢复本机整理草稿，尚未提交。" }
        loaded = true
    }
    TextButton(onClick = { open = !open }) { Text("Hub 标签、归档与关联") }
    if (open) {
        Text("这些整理仅在 Personal Hub 保存，不修改原邮箱文件夹。", style = MaterialTheme.typography.bodySmall)
        MailField("标签（每行一个）", tags, !vm.busy, 2) { tags = it }
        MailField("关联（每行 类型:对象ID）", links, !vm.busy, 2) { links = it }
        Row { Checkbox(checked = archived, onCheckedChange = { archived = it }, enabled = !vm.busy); Text("Hub 归档") }
        if (status.isNotEmpty()) Text(status)
        MailActions {
            OutlinedButton(onClick = { scope.launch { try { vm.repo.saveDraft(key, json("base" to base, "tags" to tags, "links" to links, "archived" to archived), originalContext); status = "已保存到本机，尚未提交。" } catch (_: Exception) { status = "本机保存失败，请保留编辑并重试。" } } }, enabled = loaded && !vm.busy) { Text("保存整理到本机") }
            Button(onClick = { vm.work {
                val value = json("base" to base, "tags" to tags, "links" to links, "archived" to archived)
                vm.repo.saveDraft(key, value, originalContext)
                val b = JSONObject(base)
                val fields = MailEditor(account = b.getJSONObject("data").getString("account_id"), tags = tags, links = links).data()
                vm.repo.command("/mail/messages/$id/local", "PUT", json("request_id" to dev.personalhub.shared.newId(), "base_version" to b.getLong("version"), "local" to json("tags" to fields.getJSONArray("tags"), "links" to fields.getJSONArray("links"), "archived" to archived)), originalContext)
                vm.repo.deleteDraft(key, originalContext); status = "已保存到服务器。"; vm.load(); vm.page = "home"
            } }, enabled = loaded && canWrite) { Text("保存整理到服务器") }
            TextButton(onClick = { vm.work {
                summaries = initial.getJSONArray("links").objects().map { ref ->
                    val item = vm.repo.get("/references?kind=${ref.getString("kind")}&id=${URLEncoder.encode(ref.getString("id"), "UTF-8")}").optJSONObject("item")
                    item?.let { "${it.getString("title")} · ${it.getString("detail")}" } ?: "${ref.getString("kind")}:${ref.getString("id")} · 当前不可用"
                }
            } }, enabled = !vm.busy) { Text("查看已保存关联摘要") }
        }
        summaries.forEach { Text(it) }
    }
}
