package dev.personalhub.shared

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HubShell(repo: HubRepository, title: String, content: @Composable () -> Unit) {
    val state by repo.state.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    var recovery by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(repo) { try { repo.initialize() } catch (_: Exception) { } }
    MaterialTheme(colorScheme = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()) {
        Surface(Modifier.fillMaxSize()) {
            Scaffold(topBar = {
                TopAppBar(title = { Text("Hub $title") }, actions = {
                    TextButton(onClick = { recovery = true }) { Text(if (state.pending) "待核对" else "连接与恢复") }
                })
            }) { padding ->
                Column(Modifier.padding(padding).fillMaxSize()) {
                    Text(state.status, style = MaterialTheme.typography.labelMedium,
                        color = if (state.pending || state.offline) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
                    if (state.syncing) LinearProgressIndicator(Modifier.fillMaxWidth())
                    Box(Modifier.weight(1f)) {
                        if (state.connected) key(state.contextId) { content() } else LoginPanel(repo)
                    }
                }
            }
            if (recovery) Dialog(onDismissRequest = { recovery = false }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
                Surface(Modifier.fillMaxSize()) {
                    Scaffold(topBar = {
                        TopAppBar(title = { Text("连接与恢复") }, navigationIcon = {
                            TextButton(onClick = { recovery = false }) { Text("返回") }
                        })
                    }) { padding ->
                        RecoveryPanel(repo, Modifier.padding(padding)) { recovery = false }
                    }
                }
            }
        }
    }
}

@Composable
private fun LoginPanel(repo: HubRepository) {
    val state by repo.state.collectAsStateWithLifecycle()
    val coroutine = rememberCoroutineScope()
    var origin by rememberSaveable { mutableStateOf(state.origin.ifEmpty { "http://127.0.0.1:3391" }) }
    var accessKey by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf("") }
    var confirmNew by remember { mutableStateOf(false) }
    fun login(reattach: Boolean) {
        busy = true; error = ""
        val key = accessKey
        accessKey = ""
        coroutine.launch {
            try { repo.login(origin, key, reattach) }
            catch (failure: Exception) { error = failure.message ?: "连接未完成" }
            finally { busy = false }
        }
    }
    Column(Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Text("连接个人服务", style = MaterialTheme.typography.headlineMedium)
        Text("此 App 只同步本模块。访问密钥用于登录，与密码库主密码独立。")
        OutlinedTextField(origin, { origin = it }, label = { Text("服务器地址") }, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(accessKey, { accessKey = it }, label = { Text("站点访问密钥") }, singleLine = true,
            visualTransformation = PasswordVisualTransformation(), modifier = Modifier.fillMaxWidth())
        Button(onClick = { login(false) }, enabled = !busy && accessKey.isNotBlank()) { Text(if (busy) "正在连接…" else "登录并同步") }
        if (state.contextId.isNotEmpty()) {
            Text("普通重登保留原身份、同步进度、草稿和待核对请求。")
            TextButton(onClick = { confirmNew = true }, enabled = !busy && accessKey.isNotBlank()) { Text("恢复后重新接入") }
        }
        if (error.isNotEmpty()) Text(error, color = MaterialTheme.colorScheme.error)
    }
    if (confirmNew) AlertDialog(onDismissRequest = { confirmNew = false },
        title = { Text("建立新的接入身份？") },
        text = { Text("仅用于整库恢复或明确更换服务器。原副本、草稿、身份和待核对请求将归档供核对，不能自动重放。普通会话到期应选择登录并同步。") },
        confirmButton = { TextButton(onClick = { confirmNew = false; login(true) }) { Text("保留旧内容并重新接入") } },
        dismissButton = { TextButton(onClick = { confirmNew = false }) { Text("取消") } })
}

@Composable
private fun RecoveryPanel(repo: HubRepository, modifier: Modifier, close: () -> Unit) {
    val state by repo.state.collectAsStateWithLifecycle()
    val coroutine = rememberCoroutineScope()
    var details by remember { mutableStateOf("") }
    var conflicts by rememberSaveable { mutableStateOf(false) }
    var retained by rememberSaveable { mutableStateOf(false) }
    fun run(action: suspend () -> Unit) { coroutine.launch { try { action() } catch (e: Exception) { details = e.message ?: "未完成" } } }
    if (retained) {
        Column(modifier.fillMaxSize()) {
            TextButton(onClick = { retained = false }) { Text("返回连接状态") }
            RetentionPanel(repo)
        }
        return
    }
    if (conflicts) {
        Column(modifier.fillMaxSize()) {
            TextButton(onClick = { conflicts = false }) { Text("返回连接状态") }
            ConflictPanel(repo)
        }
        return
    }
    Column(modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(state.status, style = MaterialTheme.typography.titleLarge)
        Text("本机保存、服务器保存与尚待核对是不同状态。只有完整同步并确认基线后才允许提交。")
        Text("服务器：${state.origin.ifEmpty { "未连接" }}")
        Text("本模块：${repo.scope} · 基线：${if (state.baselineReady) "完整" else "待确认"}")
        Button(onClick = { run { repo.synchronize() } }, enabled = state.connected && !state.syncing) { Text("同步本模块") }
        if (state.pending) {
            Text("原请求已冻结。核对会使用原身份、原请求键和原正文，不会建立另一笔操作。")
            Button(onClick = { run { repo.synchronize(); repo.retryPending() } }, enabled = state.connected && !state.syncing) { Text("核对并原样恢复请求") }
        }
        if (repo.scope != "vault") OutlinedButton(onClick = { conflicts = true }, enabled = state.connected) { Text("处理并发冲突") }
        else Text("密码库密文冲突请在解锁后的“冲突”页面处理。")
        OutlinedButton(onClick = { retained = true }) { Text("查看保留操作") }
        TextButton(onClick = { run { repo.clearQueryCache() } }) { Text("清理查询缓存") }
        Text("清理仅移除可重新下载的查询缓存。草稿、冻结请求、安装身份和同步副本保留。")
        TextButton(onClick = { run { repo.logout(); close() } }) { Text("退出登录并保留本机内容") }
        if (details.isNotBlank()) Text(details)
    }
}
