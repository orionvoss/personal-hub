@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
package dev.personalhub.mail

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import dev.personalhub.shared.json
import org.json.JSONArray

@Composable
internal fun MailCompose(vm: MailViewModel, canWrite: Boolean, confirm: (MailConfirmation) -> Unit) {
    val e = vm.editor ?: return
    val files = JSONArray(e.attachments).objects()
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) vm.work {
            val current = vm.editor ?: return@work
            val existing = JSONArray(current.attachments).objects()
            require(existing.size + uris.size <= 10) { "每封邮件最多 10 个附件。" }
            val added = uris.map { vm.files.stage(it) }
            vm.change(current.copy(attachments = JSONArray(existing + added).toString(), localFiles = JSONArray(JSONArray(current.localFiles).strings() + added.map { it.getString("local_file") }).toString()))
            vm.showMessage("附件已保存到本机，请明确上传附件后再保存 Hub 草稿。")
        }
    }
    Text(if (vm.draftSaved) "本机草稿 · 服务器原版本 ${e.version}" else "正在保存本机草稿…", style = MaterialTheme.typography.labelMedium)
    MailChoice("来源邮箱", e.account, vm.accounts.map { it.getString("id") to it.getJSONObject("data").getString("label") }, !vm.busy && e.version == 0L && e.mode == "new") { vm.change(e.copy(account = it)) }
    if (e.mode != "new") Text(when (e.mode) { "reply" -> "回复原邮件"; "reply_all" -> "回复全部"; else -> "转发原邮件" })
    MailField("收件人（每行一个）", e.to, !vm.busy, 2) { vm.change(e.copy(to = it)) }
    Text("可使用 姓名 <邮箱>；未编辑的结构化地址会保留原值。", style = MaterialTheme.typography.bodySmall)
    if (!vm.isCloud(e.account)) {
        var addresses by rememberSaveable(e.id) { mutableStateOf(e.cc.isNotBlank() || e.bcc.isNotBlank()) }
        TextButton(onClick = { addresses = !addresses }) { Text("抄送与密送") }
        if (addresses) {
            MailField("抄送（每行一个）", e.cc, !vm.busy, 2) { vm.change(e.copy(cc = it)) }
            MailField("密送（每行一个）", e.bcc, !vm.busy, 2) { vm.change(e.copy(bcc = it)) }
        }
    } else Text("cloud-mail 仅支持收件人；Hub 草稿不会出现在原邮箱草稿箱。", style = MaterialTheme.typography.bodySmall)
    MailField("主题", e.subject, !vm.busy) { vm.change(e.copy(subject = it)) }
    MailField("邮件正文", e.body, !vm.busy, 8) { vm.change(e.copy(body = it)) }
    Text("附件 ${files.size} / 10 · 每个最多 2 MiB", style = MaterialTheme.typography.titleSmall)
    files.forEachIndexed { index, file ->
        Text("${file.getString("name")} · ${file.getLong("bytes")} 字节 · ${if (file.has("local_file")) "仅在本机，待上传" else "已上传"}")
        TextButton(onClick = { vm.change(e.copy(attachments = JSONArray(files.filterIndexed { i, _ -> i != index }).toString())) }, enabled = !vm.busy) { Text("移除此附件") }
    }
    MailActions {
        OutlinedButton(onClick = { picker.launch(arrayOf("*/*")) }, enabled = !vm.busy && files.size < 10) { Text("选择附件") }
        if (files.any { it.has("local_file") }) OutlinedButton(onClick = { vm.work {
            var current = vm.editor ?: return@work
            val list = JSONArray(current.attachments).objects().toMutableList()
            for (i in list.indices) if (list[i].has("local_file")) {
                list[i] = vm.files.upload(list[i], current.contextId); current = current.copy(attachments = JSONArray(list).toString()); vm.change(current)
            }
            vm.showMessage("附件已上传，请核对草稿后保存或明确发送。")
        } }, enabled = canWrite) { Text("上传附件") }
    }
    var more by rememberSaveable(e.id) { mutableStateOf(false) }
    TextButton(onClick = { more = !more }) { Text("标签与关联") }
    if (more) {
        MailField("标签（每行一个）", e.tags, !vm.busy, 2) { vm.change(e.copy(tags = it)) }
        MailField("关联（每行 类型:对象ID）", e.links, !vm.busy, 2) { vm.change(e.copy(links = it)) }
    }
    MailActions {
        Button(onClick = { vm.saveServer() }, enabled = canWrite) { Text("保存 Hub 草稿") }
        OutlinedButton(onClick = { vm.saveLocal() }, enabled = !vm.busy) { Text("保存到本机") }
        if (!vm.isCloud(e.account) && !vm.isHosted(e.account)) OutlinedButton(onClick = { confirm(MailConfirmation("保存到原邮箱草稿？", "将按当前内容明确更新原邮箱草稿，不会发送。") { vm.send(true) }) }, enabled = canWrite) { Text("保存原邮箱草稿") }
    }
    Button(onClick = { confirm(MailConfirmation("明确发送这封邮件？", "来源：${vm.accountLabel(e.account)}\n收件：${e.to}\n抄送：${e.cc.ifBlank { "无" }}\n密送：${e.bcc.ifBlank { "无" }}\n主题：${e.subject}\n附件：${files.size} 个\n将保存当前草稿、冻结发送内容并明确执行。") { vm.send() }) }, enabled = canWrite, modifier = Modifier.fillMaxWidth()) { Text("发送邮件") }
    TextButton(onClick = { confirm(MailConfirmation("丢弃本机写信草稿？", "这会删除当前尚未提交的本机编辑，不会删除已保存的服务器草稿或操作记录。") { vm.discardLocal() }) }, enabled = !vm.busy) { Text("丢弃本机草稿") }
    Text("普通保存、恢复草稿和同步均不会发送。发送后若外部结果未知，请在操作页核对，不能直接重复点击发送。", style = MaterialTheme.typography.bodySmall)
    if (vm.isHosted(e.account)) Text("自建邮箱的草稿由 Hub 保存。明确发送并被邮件服务接管后，SMTP 临时失败会由同一投递队列继续重试；接受不代表已经送达。", style = MaterialTheme.typography.bodySmall)
}
