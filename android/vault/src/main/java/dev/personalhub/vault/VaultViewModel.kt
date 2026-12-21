package dev.personalhub.vault

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.personalhub.shared.HubRepository
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONArray
import org.json.JSONObject

internal data class VaultEntry(val snapshot: JSONObject, val plain: JSONObject?, val damaged: Boolean = false)
internal data class VaultEditor(
    val id: String, val base: JSONObject?, val fields: Map<String, String>,
    val editRevision: Long = 0,
)
internal data class VaultState(
    val busy: Boolean = false, val unlocked: Boolean = false, val header: JSONObject? = null,
    val count: Int = 0, val message: String = "密码库保持锁定", val entries: List<VaultEntry> = emptyList(),
    val editor: VaultEditor? = null,
    val search: String = "", val tag: String = "",
)

/** This ViewModel is intentionally never backed by SavedStateHandle. */
internal class VaultViewModel(private val repo: HubRepository) : ViewModel() {
    private val mutable = MutableStateFlow(VaultState())
    val state: StateFlow<VaultState> = mutable.asStateFlow()
    private var key: VaultCrypto.Key? = null
    private var epoch = 0L
    private var lastContext = ""
    private var loadedRevision = Long.MIN_VALUE
    private var lastTouch = System.nanoTime()
    private var foreground = true

    init {
        viewModelScope.launch {
            repo.state.collect { hub ->
                if (lastContext.isNotEmpty() && hub.contextId != lastContext) lock("身份或数据世代变化，密码库已锁定")
                lastContext = hub.contextId
                if (!hub.connected && !hub.offline && mutable.value.unlocked) lock("登录已退出，密码库已锁定")
                if (hub.revision != loadedRevision) {
                    loadedRevision = hub.revision
                    try { refresh() } catch (_: Exception) { /* repository reports transport state */ }
                }
            }
        }
        viewModelScope.launch {
            while (true) { delay(1000); if (key != null && System.nanoTime() - lastTouch >= 300000000000L) lock("五分钟未操作，密码库已锁定") }
        }
    }

    private fun update(change: (VaultState) -> VaultState) { mutable.value = change(mutable.value) }
    fun touch() { lastTouch = System.nanoTime() }
    fun visible(value: Boolean) { foreground = value; if (!value) lock("应用进入后台，密码库已锁定") else touch() }
    fun lock(message: String = "密码库已锁定") {
        epoch++; key?.close(); key = null
        update { it.copy(unlocked = false, entries = emptyList(), editor = null, search = "", tag = "", message = message) }
    }
    private fun context(): String {
        require(lastContext == repo.state.value.contextId && lastContext.isNotEmpty()) { "接入身份已变化，请重新打开密码库" }
        return lastContext
    }
    private fun check(ticket: Long) { check(ticket == epoch && foreground && lastContext == repo.state.value.contextId) { "操作已因锁定或会话变化取消" } }
    private fun run(action: suspend () -> Unit) {
        if (mutable.value.busy) return
        update { it.copy(busy = true) }
        viewModelScope.launch {
            try { touch(); action() }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { update { it.copy(message = e.message ?: "操作失败，请保留密文后重试") } }
            finally { update { it.copy(busy = false) } }
        }
    }
    private suspend fun refresh() {
        val snapshots = repo.snapshots("vault")
        val header = snapshots.find { it.optString("kind") == "header" }
        if (header?.toString() != mutable.value.header?.toString()) lock("加密头已变化，请用当前Hub 访问密钥重新解锁")
        update { it.copy(header = header, count = snapshots.count { s -> s.optString("kind") == "item" && !s.optBoolean("deleted") }) }
        if (key != null) reloadEntries(snapshots)
    }
    private suspend fun reloadEntries() = reloadEntries(repo.snapshots("vault"))
    private suspend fun reloadEntries(snapshots: List<JSONObject>) {
        val ticket = epoch; val secret = key ?: return
        val header = mutable.value.header?.getJSONObject("data") ?: return
        val entries = withContext(Dispatchers.Default) {
            snapshots.filter { it.optString("kind") == "item" && !it.optBoolean("deleted") }.map { snapshot ->
                try { VaultEntry(snapshot, VaultCrypto.decrypt(secret, header, snapshot.getString("id"), snapshot.getJSONObject("data"))) }
                catch (_: Exception) { VaultEntry(snapshot, null, true) }
            }
        }
        check(ticket); update { it.copy(entries = entries) }
    }
    fun sync() = run { repo.synchronize(); refresh(); update { it.copy(message = "密文副本已同步；提交仍需明确操作") } }
    fun initialize(password: String, confirmation: String) = run {
        val context = context()
        require(password == confirmation) { "两次Hub 访问密钥不一致" }
        require(repo.state.value.connected && repo.state.value.baselineReady && !repo.state.value.offline) { "初始化需要联网并完成基线" }
        val ticket = epoch
        require(repo.get("/vault/header").optJSONObject("vault") == null) { "远端已存在密码库，请同步并输入其Hub 访问密钥" }
        require(!repo.state.value.offline) { "初始化必须在线核对当前头" }
        val chars = password.toCharArray()
        val header = try { withContext(Dispatchers.Default) { VaultCrypto.initialize(chars) } } finally { chars.fill('\u0000') }
        check(ticket)
        repo.command("/vault/header", "POST", JSONObject().put("request_id", VaultCrypto.id()).put("base_version", 0).put("data", header), context)
        refresh(); update { it.copy(message = "密码库初始化已确认，请输入Hub 访问密钥解锁") }
    }
    fun unlock(password: String) = run {
        val ticket = epoch; val header = mutable.value.header ?: error("请先联网初始化密码库")
        val chars = password.toCharArray()
        val next = try { withContext(Dispatchers.Default) { VaultCrypto.unlock(chars, header.getJSONObject("data")) } }
            finally { chars.fill('\u0000') }
        try { check(ticket) } catch (e: Exception) { next.close(); throw e }
        key?.close(); key = next; touch(); update { it.copy(unlocked = true, message = "已在本机解锁；服务器只持有密文") }
        reloadEntries()
    }
    fun search(value: String) { touch(); update { it.copy(search = value) } }
    fun tag(value: String) { touch(); update { it.copy(tag = value) } }
    private fun fields(value: JSONObject): Map<String, String> = listOf("title", "username", "password", "url", "note", "tags", "links").associateWith {
        when (it) {
            "tags" -> value.getJSONArray(it).let { a -> (0 until a.length()).joinToString(", ") { i -> a.getString(i) } }
            "links" -> value.getJSONArray(it).let { a -> (0 until a.length()).joinToString("\n") { i -> a.getJSONObject(i).let { l -> "${l.getString("kind")}:${l.getString("id")}" } } }
            else -> value.getString(it)
        }
    }
    private fun plain(editor: VaultEditor): JSONObject {
        val value = VaultCrypto.empty()
        editor.fields.filterKeys { it != "tags" && it != "links" }.forEach { (name, text) -> value.put(name, text) }
        val tags = JSONArray(); editor.fields.getValue("tags").split(',').map(String::trim).filter(String::isNotEmpty).distinct().forEach(tags::put)
        val links = JSONArray()
        editor.fields.getValue("links").lines().map(String::trim).filter(String::isNotEmpty).forEach {
            val parts = it.split(':'); require(parts.size == 2) { "关联每行填写 类型:ID" }
            links.put(JSONObject().put("kind", parts[0]).put("id", parts[1]))
        }
        return VaultCrypto.validatePlain(value.put("tags", tags).put("links", links))
    }
    fun newEntry() { if (key == null) return; touch(); update { it.copy(editor = VaultEditor(VaultCrypto.id(), null, fields(VaultCrypto.empty())), message = "尚未加密保存") } }
    fun edit(entry: VaultEntry) { if (key == null || entry.plain == null) return; touch(); update { it.copy(editor = VaultEditor(entry.snapshot.getString("id"), entry.snapshot, fields(entry.plain)), message = "保存时在本机加密") } }
    fun field(name: String, text: String) {
        touch(); val editor = mutable.value.editor ?: return
        update { it.copy(editor = editor.copy(fields = editor.fields + (name to text), editRevision = editor.editRevision + 1), message = "尚未保存") }
    }
    fun generate(length: Int) { try { field("password", VaultCrypto.generate(length)) } catch (_: Exception) { update { it.copy(message = "密码长度需为 12–128") } } }
    fun closeEditor() { update { it.copy(editor = null) } }
    fun submit() = run {
        val context = context()
        val editor = mutable.value.editor ?: error("没有正在编辑的条目")
        val ticket = epoch
        val secret = key ?: error("请先解锁")
        val header = mutable.value.header!!.getJSONObject("data")
        val value = VaultCrypto.validatePlain(plain(editor), true)
        val candidate = withContext(Dispatchers.Default) { VaultCrypto.encrypt(secret, header, editor.id, value) }
        check(ticket)
        require(mutable.value.editor === editor) { "编辑已变化，请重新保存" }
        val base = editor.base
        val body = JSONObject().put("request_id", VaultCrypto.id()).put("base_version", base?.getLong("version") ?: 0)
            .put("data", candidate)
        if (base == null) body.put("id", editor.id)
        repo.command(if (base == null) "/vault/items" else "/vault/items/${editor.id}", if (base == null) "POST" else "PUT", body, context)
        update { it.copy(editor = null, message = "已保存到服务器") }; refresh()
    }
    fun deleteEntry() = run {
        val context = context()
        val editor = mutable.value.editor ?: error("未选择条目"); val base = editor.base ?: error("此条目尚未提交服务器")
        repo.command("/vault/items/${editor.id}", "DELETE", JSONObject().put("request_id", VaultCrypto.id()).put("base_version", base.getLong("version")), context)
        update { it.copy(editor = null, message = "服务器已确认删除；原 ID 不再复活") }; refresh()
    }
    fun changePassword(old: String, next: String, confirm: String) = run {
        val context = context()
        require(next == confirm) { "两次新Hub 访问密钥不一致" }
        require(repo.state.value.connected && !repo.state.value.offline) { "修改Hub 访问密钥需要联网" }
        val ticket = epoch; val latest = repo.get("/vault/header").getJSONObject("vault")
        require(!repo.state.value.offline) { "修改Hub 访问密钥必须在线读取最新头" }
        val oldChars = old.toCharArray(); val nextChars = next.toCharArray()
        val data = try { withContext(Dispatchers.Default) { VaultCrypto.rewrap(oldChars, nextChars, latest.getJSONObject("data")) } }
            finally { oldChars.fill('\u0000'); nextChars.fill('\u0000') }
        check(ticket)
        repo.command("/vault/header", "PUT", JSONObject().put("request_id", VaultCrypto.id()).put("base_version", latest.getLong("version")).put("data", data), context)
        lock("Hub 访问密钥变更已确认，请重新解锁；此次仅重包数据密钥，不是密钥轮换"); refresh()
    }
    override fun onCleared() { lock(); super.onCleared() }
}
