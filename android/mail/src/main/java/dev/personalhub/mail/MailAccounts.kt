@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
package dev.personalhub.mail

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import dev.personalhub.shared.json
import org.json.JSONObject

@Composable
internal fun MailAccounts(vm: MailViewModel, canWrite: Boolean, edit: (JSONObject?) -> Unit, confirm: (MailConfirmation) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    var authorizationStarted by rememberSaveable { mutableStateOf(false) }
    DisposableEffect(owner, authorizationStarted) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME && authorizationStarted) { authorizationStarted = false; vm.refresh() }
        }
        owner.lifecycle.addObserver(observer)
        onDispose { owner.lifecycle.removeObserver(observer) }
    }
    MailActions {
        Button(onClick = { edit(null) }, enabled = canWrite) { Text("添加邮箱") }
        OutlinedButton(onClick = { vm.refresh() }, enabled = !vm.busy) { Text("核对账户状态") }
    }
    Text("授权在服务器保存。返回 App 后核对账户状态，再明确同步原邮箱。", style = MaterialTheme.typography.bodySmall)
    if (vm.accounts.isEmpty()) Text("尚未添加邮箱。可连接服务器已配置的 Gmail、Outlook、自建域名邮箱或 cloud-mail。")
    vm.accounts.forEach { s ->
        val d = s.getJSONObject("data")
        OutlinedCard(Modifier.fillMaxWidth().testTag("mail-account-${s.getString("id")}")) { Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(d.getString("label"), style = MaterialTheme.typography.titleMedium)
            Text(d.nullString("address") ?: "尚未选择来源邮箱")
            Text("${mailProviderName(d.getString("provider"))} · ${if (d.getBoolean("enabled")) accountNames[d.getString("status")] else "已停用"}")
            Text(d.nullString("last_sync_at")?.let { "最后完整同步 $it" } ?: "尚无完整同步", style = MaterialTheme.typography.bodySmall)
            d.nullString("error")?.let { Text(mailErrorText(it), color = MaterialTheme.colorScheme.error) }
            MailActions {
                OutlinedButton(onClick = { vm.chooseAccount(s.getString("id")); vm.tab = "messages"; vm.messages() }) { Text("查看邮件") }
                TextButton(onClick = { edit(s) }, enabled = canWrite) { Text("设置") }
                OutlinedButton(onClick = {
                    if (d.getString("provider") == "hosted") vm.openHosted(s)
                    else if (d.getString("provider") == "cloud_mail") vm.openCloud(s) else vm.work {
                        val url = vm.authorizationUrl(s); val uri = Uri.parse(url)
                        require(uri.scheme == "https" || (uri.scheme == "http" && uri.host in setOf("localhost", "127.0.0.1", "::1", "10.0.2.2"))) { "服务器返回的授权地址不是安全连接。" }
                        authorizationStarted = true
                        context.startActivity(Intent(Intent.ACTION_VIEW, uri))
                    }
                }, enabled = canWrite) { Text(if (d.getString("provider") == "hosted") { if (d.isNull("remote_id")) "创建 / 连接邮箱" else "重新连接" } else if (d.isNull("remote_id")) "授权连接" else "重新授权") }
                if (d.getString("provider") in setOf("gmail", "graph") && d.getString("status") == "ready") {
                    TextButton(onClick = { confirm(MailConfirmation("断开邮箱授权？", "将移除 Personal Hub 保存的授权并终止未完成授权流程。邮件、草稿和未知发送记录仍保留；提供方账户中的应用许可可在 Google / Microsoft 安全设置中撤销。") { vm.disconnect(s) }) }, enabled = canWrite) { Text("断开授权") }
                }
                Button(onClick = { confirm(MailConfirmation("同步原邮箱？", "将明确连接 ${d.getString("label")}，读取当前邮件和内容。不会发送邮件。") { vm.queue(s.getString("id"), json("type" to "sync")) }) }, enabled = canWrite && d.getBoolean("enabled") && d.getString("status") == "ready") { Text("同步原邮箱") }
            }
        } }
    }
}

@Composable
internal fun MailAccountEditor(vm: MailViewModel, snapshot: JSONObject?, canWrite: Boolean) {
    val key = snapshot?.getString("id") ?: "new"
    val d = snapshot?.getJSONObject("data")
    var label by rememberSaveable(key) { mutableStateOf(d?.getString("label") ?: "") }
    var provider by rememberSaveable(key) { mutableStateOf(d?.getString("provider") ?: "graph") }
    var origin by rememberSaveable(key) { mutableStateOf(d?.getString("config_id") ?: "") }
    var enabled by rememberSaveable(key) { mutableStateOf(d?.getBoolean("enabled") ?: true) }
    val config = vm.config
    MailField("邮箱显示名称", label, !vm.busy) { label = it }
    MailChoice("来源", provider, listOf("graph" to "Outlook / Microsoft Graph", "gmail" to "Gmail", "hosted" to "自建域名邮箱", "cloud_mail" to "cloud-mail"), !vm.busy && snapshot == null) { provider = it }
    if (provider == "cloud_mail") {
        val origins = config?.optJSONArray("cloud_origins")?.strings().orEmpty()
        MailChoice("服务器允许的来源", origin, (origins + listOfNotNull(d?.getString("config_id"))).distinct().map { it to it }, !vm.busy && snapshot == null) { origin = it }
        Text("此来源不支持 Cc/Bcc、回复全部、远端草稿、移动或标未读。", style = MaterialTheme.typography.bodySmall)
    } else if (provider == "hosted") {
        Text("由你自己的 Linux 服务器收取、保存并直接发送邮件。保存后可创建允许域名下的邮箱地址，或连接已有身份。", style = MaterialTheme.typography.bodySmall)
        Text("可用域名：${config?.optJSONArray("hosted_domains")?.strings()?.joinToString("、").orEmpty().ifBlank { "尚未配置" }}", style = MaterialTheme.typography.bodySmall)
    } else {
        Text("通过系统浏览器登录提供方，授权完成后返回 App 并读取服务器连接状态。", style = MaterialTheme.typography.bodySmall)
        if (provider == "gmail") Text("Gmail 邮件可以同时具有多个标签。归档只移出收件箱，删除进入 Gmail 垃圾箱。", style = MaterialTheme.typography.bodySmall)
    }
    if (snapshot != null) Row { Checkbox(checked = enabled, onCheckedChange = { enabled = it }, enabled = !vm.busy); Text("启用此连接") }
    Text(if (config?.optBoolean("credentials_ready") == true) "服务端凭据保护已就绪。" else "服务端连接配置未就绪或尚未读取。")
    Button(onClick = { vm.saveAccount(snapshot?.getString("id"), snapshot?.getLong("version") ?: 0, provider, origin, label, enabled) }, enabled = canWrite && (snapshot != null || (provider in setOf("graph", "gmail", "hosted") && config?.optBoolean(provider) == true) || (provider == "cloud_mail" && origin.isNotBlank()))) { Text("保存邮箱设置") }
}

@Composable
internal fun MailCloudAuthorization(vm: MailViewModel, canWrite: Boolean) {
    var email by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(owner) {
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_STOP) password = "" }
        owner.lifecycle.addObserver(observer); onDispose { owner.lifecycle.removeObserver(observer); password = "" }
    }
    Text(vm.cloudAccount?.getJSONObject("data")?.getString("label") ?: "连接邮箱")
    Text("登录信息仅提交给服务器用于既有来源授权，不保存到本机草稿。选择票据只能由当前登录会话使用。", style = MaterialTheme.typography.bodySmall)
    MailField("来源登录邮箱", email, !vm.busy) { email = it }
    OutlinedTextField(value = password, onValueChange = { password = it }, label = { Text("来源登录密码") }, visualTransformation = PasswordVisualTransformation(), singleLine = true, enabled = !vm.busy, modifier = Modifier.fillMaxWidth())
    Button(onClick = { val value = password; password = ""; vm.cloudLogin(email.trim(), value) }, enabled = canWrite && email.isNotBlank() && password.isNotEmpty()) { Text("授权并读取可选邮箱") }
    vm.cloudChoices.forEach { remote -> OutlinedButton(onClick = { vm.cloudSelect(remote.getString("id")) }, enabled = canWrite, modifier = Modifier.fillMaxWidth()) { Text(remote.getString("address") + remote.optString("name").takeIf { it.isNotEmpty() }?.let { " · $it" }.orEmpty()) } }
    TextButton(onClick = vm::closeCloud) { Text("取消授权选择") }
}
