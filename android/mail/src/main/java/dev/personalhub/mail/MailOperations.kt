@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
package dev.personalhub.mail

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import dev.personalhub.shared.json

@Composable
internal fun MailOperations(vm: MailViewModel, canWrite: Boolean, confirm: (MailConfirmation) -> Unit) {
    OutlinedButton(onClick = { vm.refresh() }, enabled = !vm.busy) { Text("刷新操作结果") }
    val ops = vm.objects("operation").sortedByDescending { it.getString("id") }
    if (ops.isEmpty()) Text("暂无操作记录。保存草稿不会建立发送任务。")
    ops.forEach { s ->
        val d = s.getJSONObject("data"); val a = d.getJSONObject("action"); val state = d.getString("state"); val type = a.getString("type")
        OutlinedCard(Modifier.fillMaxWidth().testTag("mail-operation-${s.getString("id")}")) { Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("${actionNames[type]} · ${vm.accountLabel(d.getString("account_id"))}", style = MaterialTheme.typography.titleMedium)
            Text(operationNames[state] ?: state, color = if (state in setOf("unknown", "conflict", "failed")) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary)
            if (vm.isHosted(d.getString("account_id")) && type == "send" && state == "accepted") Text("自建邮件服务已接管投递队列。临时 SMTP 失败由同一封邮件继续重试；已发送副本不代表对方已收取。", style = MaterialTheme.typography.bodySmall)
            Text("操作版本 ${s.getLong("version")}", style = MaterialTheme.typography.bodySmall)
            if (state == "in_flight") Text(mailPhaseText(d.getString("phase")), style = MaterialTheme.typography.bodySmall)
            if (type == "send" && vm.isHosted(d.getString("account_id")) && d.getString("phase").startsWith("smtp_")) Text(mailPhaseText(d.getString("phase")), style = MaterialTheme.typography.bodySmall)
            d.optJSONObject("frozen_draft")?.let { draft ->
                Text("冻结主题：${draft.getString("subject")}")
                Text("收件：${formatAddresses(draft.getJSONArray("to"))}\n抄送：${formatAddresses(draft.getJSONArray("cc"))}\n密送：${formatAddresses(draft.getJSONArray("bcc"))}")
                var expanded by rememberSaveable(s.getString("id")) { mutableStateOf(false) }
                Text(draft.getString("body_text"), maxLines = if (expanded) Int.MAX_VALUE else 8)
                Text("附件 ${draft.getJSONArray("attachments").length()} 个", style = MaterialTheme.typography.bodySmall)
                if (expanded) draft.getJSONArray("attachments").objects().forEach { attachment ->
                    Text("${attachment.getString("name")} · ${attachment.getLong("bytes")} 字节", style = MaterialTheme.typography.bodySmall)
                }
                TextButton(onClick = { expanded = !expanded }) { Text(if (expanded) "收起冻结内容" else "查看完整冻结内容") }
            }
            if (!d.isNull("error")) Text(mailErrorText(d.getString("error")), color = MaterialTheme.colorScheme.error)
            MailActions {
                if (state == "queued") {
                    Button(onClick = { confirm(MailConfirmation("明确执行此任务？", "请核对上方冻结内容。执行会联系原邮箱服务。") { vm.execute(s) }) }, enabled = canWrite) { Text("明确执行") }
                    TextButton(onClick = { confirm(MailConfirmation("取消尚未执行的任务？", "此操作只记录取消，不会联系原邮箱。") { vm.resolve(s, "cancel") }) }, enabled = canWrite) { Text("取消任务") }
                }
                if (state in setOf("unknown", "accepted") && type == "send") TextButton(onClick = { confirm(MailConfirmation("已核对为已发送？", "请先在来源邮箱核对。这里只记录你的结论，不会再次发送，也不承诺收件人收到。") { vm.resolve(s, "mark_sent") }) }, enabled = canWrite) { Text("我已核对：已发送") }
                if (state == "unknown") TextButton(onClick = { confirm(MailConfirmation("已核对为未成功？", "这里只记录核对结果，不会重新执行。") { vm.resolve(s, "mark_not_sent") }) }, enabled = canWrite) { Text("我已核对：未成功") }
                if (state in setOf("unknown", "failed") && type == "send") {
                    if (vm.isHosted(d.getString("account_id"))) OutlinedButton(onClick = { confirm(MailConfirmation("核对失败地址后另写？", "原邮件可能已部分投递。将准备一份清空收件人的本机草稿，请先查看退信与投递状态，只填入需要重新发送的地址；现在不会发送。") { vm.redraftHostedFailure(s) }) }, enabled = !vm.busy) { Text("核对地址并另建草稿") }
                    else OutlinedButton(onClick = { confirm(MailConfirmation("再次发送可能重复", "原发送可能已经成功。再次发送复用本次冻结内容，即使草稿后来改变也不采用新内容。确认建立新的明确发送操作？") { vm.retry(s) }) }, enabled = canWrite) { Text("再次发送（可能重复）") }
                }
                if (state == "conflict" && type in setOf("send", "save_draft") && !d.isNull("frozen_draft")) OutlinedButton(onClick = { vm.independent(s) }, enabled = !vm.busy) { Text("用此内容另建独立草稿") }
                if (state in setOf("unknown", "accepted", "conflict")) TextButton(onClick = { confirm(MailConfirmation("同步原邮箱以便核对？", "只读取来源状态，不会重新发送。") { vm.queue(d.getString("account_id"), json("type" to "sync")) }) }, enabled = canWrite) { Text("同步原邮箱以便核对") }
            }
        } }
    }
}
