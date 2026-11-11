package dev.personalhub.mail

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner

@Composable
internal fun MailHostedAuthorization(vm: MailViewModel, canWrite: Boolean, confirm: (MailConfirmation) -> Unit) {
    val opened = vm.hostedAccount ?: return
    val account = vm.account(opened.getString("id")) ?: opened
    val data = account.getJSONObject("data")
    val domains = vm.config?.optJSONArray("hosted_domains")?.strings().orEmpty()
    val canProvision = vm.config?.optBoolean("hosted_provisioning") == true && data.isNull("remote_id")
    var creating by rememberSaveable(account.getString("id")) { mutableStateOf(canProvision) }
    var localPart by rememberSaveable(account.getString("id")) { mutableStateOf("") }
    var domain by rememberSaveable(account.getString("id")) { mutableStateOf(domains.firstOrNull().orEmpty()) }
    var address by rememberSaveable(account.getString("id")) { mutableStateOf(data.nullString("address").orEmpty()) }
    var password by remember { mutableStateOf("") }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(owner) {
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_STOP) password = "" }
        owner.lifecycle.addObserver(observer)
        onDispose { owner.lifecycle.removeObserver(observer); password = "" }
    }
    Text(data.getString("label"), style = MaterialTheme.typography.titleMedium)
    Text("域名的 DNS、TLS 与发信身份需先按部署说明配置。此页面只操作本人的自建邮箱，不修改 DNS。", style = MaterialTheme.typography.bodySmall)
    if (canProvision) MailActions {
        FilterChip(selected = creating, onClick = { creating = true; password = "" }, label = { Text("创建新地址") })
        FilterChip(selected = !creating, onClick = { creating = false }, label = { Text("连接已有邮箱") })
    }
    if (creating && canProvision) {
        MailField("邮箱地址前缀", localPart, !vm.busy) { localPart = it }
        MailChoice("自有域名", domain, domains.map { it to it }, !vm.busy) { domain = it }
        val target = "${localPart.trim()}@$domain"
        Text("将创建：$target")
        Text("服务器生成并加密保存内部访问身份。App 无需保存邮箱密码。", style = MaterialTheme.typography.bodySmall)
        Button(onClick = {
            confirm(MailConfirmation("创建此自建邮箱地址？", target + "\n地址会由你的邮件服务器承接收件和投递。已有同名地址不会被重置或覆盖。") { vm.provisionHosted(target) })
        }, enabled = canWrite && localPart.isNotBlank() && domain in domains && !localPart.contains('@')) { Text("创建邮箱地址") }
    } else {
        val connectedAddress = data.nullString("address") ?: address
        MailField("自建邮箱地址", connectedAddress, !vm.busy && data.isNull("remote_id")) { address = it }
        OutlinedTextField(value = password, onValueChange = { password = it }, label = { Text("自建邮箱访问密码") },
            visualTransformation = PasswordVisualTransformation(), singleLine = true, enabled = !vm.busy, modifier = Modifier.fillMaxWidth())
        Text("由 Hub 创建的此地址可留空密码，使用服务器已保管的访问身份重新连接。其他既有邮箱需输入密码；输入不进入本机草稿或请求历史，离开 App 后会清空。", style = MaterialTheme.typography.bodySmall)
        Button(onClick = { val secret = password; password = ""; vm.authorizeHosted(connectedAddress.trim(), secret) }, enabled = canWrite && connectedAddress.isNotBlank()) { Text("连接已有邮箱") }
    }
    TextButton(onClick = vm::closeHosted) { Text("取消连接") }
}
