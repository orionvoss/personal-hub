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
    val editRevision: Long = 0, val savedRevision: Long = -1,
)
internal data class VaultState(
    val busy: Boolean = false, val unlocked: Boolean = false, val header: JSONObject? = null,
    val count: Int = 0, val message: String = "密码库保持锁定", val entries: List<VaultEntry> = emptyList(),
    val draftIds: List<String> = emptyList(), val editor: VaultEditor? = null,
    val conflicts: List<JSONObject> = emptyList(), val conflict: JSONObject? = null,
    val comparison: Map<String, JSONObject?> = emptyMap(), val search: String = "", val tag: String = "",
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
    private var saveJob: Job? = null
    private var foreground = true
    private val draftKey = "vault-cipher-drafts-v1"
    private val draftMutex = Mutex()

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
    fun lock(message: String = "密码库已锁定，已保存的密文草稿仍保留") {
        epoch++; saveJob?.cancel(); saveJob = null; key?.close(); key = null
        update { it.copy(unlocked = false, entries = emptyList(), editor = null, comparison = emptyMap(), conflict = null, search = "", tag = "", message = message) }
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
    private suspend fun records(): List<JSONObject> {
        val values = repo.draft(draftKey)?.optJSONArray("entries") ?: return emptyList()
        return (0 until values.length()).map { values.getJSONObject(it) }
    }
    private suspend fun draftIds() { val ids = records().map { it.getString("entity_id") }; update { it.copy(draftIds = ids) } }
    private suspend fun removeDraft(id: String, expectedContext: String = context()) = draftMutex.withLock {
        val array = JSONArray(); records().filter { it.getString("entity_id") != id }.forEach(array::put)
        repo.saveDraft(draftKey, JSONObject().put("format", 1).put("entries", array), expectedContext); draftIds()
    }
    private suspend fun refresh() {
        val snapshots = repo.snapshots("vault")
        val header = snapshots.find { it.optString("kind") == "header" }
        if (header?.toString() != mutable.value.header?.toString()) lock("加密头已变化，请用当前主密码重新解锁")
        update { it.copy(header = header, count = snapshots.count { s -> s.optString("kind") == "item" && !s.optBoolean("deleted") }) }
        draftIds()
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
        require(password == confirmation) { "两次主密码不一致" }
        require(repo.state.value.connected && repo.state.value.baselineReady && !repo.state.value.offline) { "初始化需要联网并完成基线" }
        val ticket = epoch
        require(repo.get("/vault/header").optJSONObject("vault") == null) { "远端已存在密码库，请同步并输入其主密码" }
        require(!repo.state.value.offline) { "初始化必须在线核对当前头" }
        val chars = password.toCharArray()
        val header = try { withContext(Dispatchers.Default) { VaultCrypto.initialize(chars) } } finally { chars.fill('\u0000') }
        check(ticket)
        repo.command("/vault/header", "POST", JSONObject().put("request_id", VaultCrypto.id()).put("base_version", 0).put("data", header), context)
        refresh(); update { it.copy(message = "密码库初始化已确认，请输入主密码解锁") }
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
    fun edit(entry: VaultEntry) { if (key == null || entry.plain == null) return; touch(); update { it.copy(editor = VaultEditor(entry.snapshot.getString("id"), entry.snapshot, fields(entry.plain)), message = "编辑后先保存为密文草稿") } }
    fun field(name: String, text: String) {
        touch(); val editor = mutable.value.editor ?: return
        update { it.copy(editor = editor.copy(fields = editor.fields + (name to text), editRevision = editor.editRevision + 1), message = "正在准备加密草稿") }
        saveJob?.cancel(); saveJob = viewModelScope.launch { delay(600); try { saveCipher() } catch (_: CancellationException) { } catch (_: Exception) { update { it.copy(message = "尚未加密保存，请检查网址、关联和字段长度") } } }
    }
    fun generate(length: Int) { try { field("password", VaultCrypto.generate(length)) } catch (_: Exception) { update { it.copy(message = "密码长度需为 12–128") } } }
    private suspend fun saveCipher(): JSONObject = draftMutex.withLock {
        val context = context()
        val ticket = epoch; val editor = mutable.value.editor ?: error("没有正在编辑的条目")
        val value = plain(editor); val secret = key ?: error("请先解锁")
        val header = mutable.value.header!!.getJSONObject("data")
        val candidate = withContext(Dispatchers.Default) { VaultCrypto.encrypt(secret, header, editor.id, value) }
        check(ticket)
        require(mutable.value.editor?.editRevision == editor.editRevision && mutable.value.editor?.id == editor.id) { "编辑已变化，请继续保存" }
        val draft = JSONObject().put("entity_id", editor.id).put("base", editor.base ?: JSONObject.NULL)
            .put("candidate", candidate).put("edit_revision", editor.editRevision)
        val entries = records().filter { it.getString("entity_id") != editor.id } + draft
        require(entries.size <= 256) { "密文草稿已达 256 条，请核对后处理" }
        val body = JSONObject().put("format", 1).put("entries", JSONArray(entries))
        require(body.toString().toByteArray(Charsets.UTF_8).size <= 33554432) { "密文草稿超过 32 MiB" }
        check(ticket); repo.saveDraft(draftKey, body, context); check(ticket)
        update { it.copy(editor = it.editor?.takeIf { e -> e.id == editor.id }?.copy(savedRevision = editor.editRevision), message = "已保存到本机：加密草稿，尚未提交服务器") }
        draftIds(); draft
    }
    fun saveDraft() = run { saveJob?.cancelAndJoin(); saveCipher() }
    fun closeEditor() = run { saveJob?.cancelAndJoin(); val editor = mutable.value.editor ?: return@run; if (editor.savedRevision != editor.editRevision) saveCipher(); update { it.copy(editor = null) } }
    fun discardUnsaved() { saveJob?.cancel(); update { it.copy(editor = null, message = "已关闭编辑；已有密文草稿仍保留") } }
    fun restoreDraft(id: String) = run {
        val ticket = epoch; val draft = records().find { it.getString("entity_id") == id } ?: error("草稿不存在")
        val secret = key ?: error("请先解锁")
        val plain = withContext(Dispatchers.Default) { VaultCrypto.decrypt(secret, mutable.value.header!!.getJSONObject("data"), id, draft.getJSONObject("candidate")) }
        check(ticket)
        update { it.copy(editor = VaultEditor(id, draft.optJSONObject("base"), fields(plain)), message = "已恢复密文草稿，保留保存时的共同版本；提交前请核对") }
    }
    fun deleteDraft(id: String) = run { removeDraft(id); update { it.copy(message = "已删除所选本机密文草稿") } }
    fun submit() = run {
        val context = context()
        saveJob?.cancelAndJoin(); val editor = mutable.value.editor ?: error("没有正在编辑的条目")
        VaultCrypto.validatePlain(plain(editor), true)
        val draft = saveCipher(); val base = draft.optJSONObject("base")
        val body = JSONObject().put("request_id", VaultCrypto.id()).put("base_version", base?.getLong("version") ?: 0)
            .put("data", draft.getJSONObject("candidate"))
        if (base == null) body.put("id", editor.id)
        repo.command(if (base == null) "/vault/items" else "/vault/items/${editor.id}", if (base == null) "POST" else "PUT", body, context)
        removeDraft(editor.id, context); update { it.copy(editor = null, message = "已保存到服务器") }; refresh()
    }
    fun deleteEntry() = run {
        val context = context()
        val editor = mutable.value.editor ?: error("未选择条目"); val base = editor.base ?: error("此条目尚未提交服务器")
        repo.command("/vault/items/${editor.id}", "DELETE", JSONObject().put("request_id", VaultCrypto.id()).put("base_version", base.getLong("version")), context)
        removeDraft(editor.id, context); update { it.copy(editor = null, message = "服务器已确认删除；原 ID 不再复活") }; refresh()
    }
    fun changePassword(old: String, next: String, confirm: String, conflict: Boolean = false) = run {
        val context = context()
        require(next == confirm) { "两次新主密码不一致" }
        require(repo.state.value.connected && !repo.state.value.offline) { "修改主密码需要联网" }
        val ticket = epoch; val latest = repo.get("/vault/header").getJSONObject("vault")
        require(!repo.state.value.offline) { "修改主密码必须在线读取最新头" }
        val oldChars = old.toCharArray(); val nextChars = next.toCharArray()
        val data = try { withContext(Dispatchers.Default) { VaultCrypto.rewrap(oldChars, nextChars, latest.getJSONObject("data")) } }
            finally { oldChars.fill('\u0000'); nextChars.fill('\u0000') }
        check(ticket)
        if (conflict) {
            val current = mutable.value.conflict ?: error("请重新打开冲突")
            require(current.getJSONObject("current").getLong("version") == latest.getLong("version")) { "当前头已变化，请重新打开冲突" }
            decide("submit", JSONObject().put("vault_object_id", "vault-header").put("operation", JSONObject().put("type", "rewrap").put("data", data)), context)
        } else repo.command("/vault/header", "PUT", JSONObject().put("request_id", VaultCrypto.id()).put("base_version", latest.getLong("version")).put("data", data), context)
        lock("主密码变更已确认，请重新解锁；此次仅重包数据密钥，不是密钥轮换"); refresh()
    }
    fun loadConflicts() = run {
        val rows = mutableListOf<JSONObject>(); var after: String? = null
        do {
            val page = repo.get("/sync/conflicts" + (after?.let { "?after=$it" } ?: ""))
            val list = page.getJSONArray("conflicts"); for (i in 0 until list.length()) rows += list.getJSONObject(i)
            after = if (page.getBoolean("has_more")) page.getString("next_after") else null
        } while (after != null)
        update { it.copy(conflicts = rows, message = if (rows.isEmpty()) "没有待处理冲突" else "请选择冲突，在本机解密比较") }
    }
    fun openConflict(id: String) = run { readConflict(id) }
    private suspend fun readConflict(id: String) {
        val ticket = epoch; val conflict = repo.get("/vault/conflicts/$id").getJSONObject("conflict")
        val comparison = mutableMapOf<String, JSONObject?>()
        if (conflict.getString("entity_id") != "vault-header" && key != null) {
            val secret = key!!; val header = mutable.value.header!!.getJSONObject("data")
            for (field in listOf("base", "local", "remote", "current")) {
                val snapshot = conflict.optJSONObject(field)
                comparison[field] = if (snapshot == null || snapshot.optBoolean("deleted")) null else withContext(Dispatchers.Default) {
                    VaultCrypto.decrypt(secret, header, snapshot.getString("id"), snapshot.getJSONObject("data"))
                }
                check(ticket)
            }
        }
        check(ticket); update { it.copy(conflict = conflict, comparison = comparison) }
    }
    fun closeConflict() { update { it.copy(conflict = null, comparison = emptyMap()) } }
    private suspend fun decide(action: String, command: JSONObject? = null, expectedContext: String = context()) {
        val current = mutable.value.conflict ?: error("请先打开冲突")
        require(repo.state.value.contextId.endsWith(":" + current.getString("generation"))) { "冲突属于旧数据世代，请保留候选供人工核对" }
        require(!current.getBoolean("resolved")) { "冲突已处理" }
        val decision = VaultCrypto.id(); val version = current.optJSONObject("current")?.getLong("version") ?: 0
        val body = JSONObject().put("decision_id", decision).put("expected_version", version).put("action", action).put("confirm", true)
        if (command != null) {
            require(current.getBoolean("base_available")) { "共同基准不可用，请重新建立完整基线" }
            body.put("command", command.put("request_id", decision).put("base_version", if (action == "recreate") 0 else version))
        }
        val id = current.getString("id")
        repo.command("/vault/conflicts/$id/decision", "POST", body, expectedContext)
        repo.command("/vault/conflicts/$id/apply", "POST", JSONObject().put("decision_id", decision), expectedContext)
        update { it.copy(message = "冲突处理已确认", conflict = null, comparison = emptyMap(), conflicts = it.conflicts.filterNot { c -> c.getString("id") == id }) }
        refresh()
    }
    fun keepRemote() = run { decide("keep_remote") }
    fun resumeDecision(id: String) = run {
        val context = context()
        val conflict = mutable.value.conflict ?: error("请打开冲突")
        repo.command("/vault/conflicts/${conflict.getString("id")}/apply", "POST", JSONObject().put("decision_id", id), context)
        readConflict(conflict.getString("id")); refresh()
    }
    fun ownsDecision(decision: JSONObject): Boolean = decision.optString("client_id") == repo.state.value.contextId.substringBefore(':')
    fun chooseLocal() = run {
        val conflict = mutable.value.conflict ?: error("请打开冲突")
        if (conflict.optJSONObject("local")?.optBoolean("deleted") == true) {
            require(conflict.optJSONObject("current")?.optBoolean("deleted") != true) { "当前已经删除，请保留当前值" }
            decide("submit", JSONObject().put("vault_object_id", conflict.getString("entity_id")).put("operation", JSONObject().put("type", "delete")))
        } else putChoice(mutable.value.comparison["local"] ?: error("本地候选尚未解密"))
    }
    fun chooseFields(choices: Map<String, String>) = run {
        val values = mutable.value.comparison
        val local = values["local"] ?: error("本地候选不可用"); val current = values["current"] ?: error("当前候选不可用")
        val result = JSONObject(current.toString())
        for (field in listOf("title", "username", "password", "url", "note", "tags", "links")) {
            if (local.get(field).toString() != current.get(field).toString()) {
                val side = choices[field]; require(side == "local" || side == "current") { "请明确选择每个不同字段" }
                result.put(field, values[side]!!.get(field))
            }
        }
        putChoice(result)
    }
    private suspend fun putChoice(value: JSONObject) {
        val context = context()
        val ticket = epoch; val conflict = mutable.value.conflict ?: error("请打开冲突")
        val recreate = conflict.optJSONObject("current")?.optBoolean("deleted") == true
        val id = if (recreate) VaultCrypto.id() else conflict.getString("entity_id")
        val secret = key ?: error("请先解锁")
        val header = mutable.value.header!!.getJSONObject("data")
        val cipher = withContext(Dispatchers.Default) { VaultCrypto.encrypt(secret, header, id, value) }; check(ticket)
        decide(if (recreate) "recreate" else "submit", JSONObject().put("vault_object_id", id).put("operation", JSONObject().put("type", "put").put("data", cipher)), context)
    }
    override fun onCleared() { lock(); super.onCleared() }
}
