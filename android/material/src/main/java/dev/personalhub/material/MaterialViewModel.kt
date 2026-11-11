package dev.personalhub.material

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import dev.personalhub.shared.HubException
import dev.personalhub.shared.HubRepository
import dev.personalhub.shared.json
import dev.personalhub.shared.newId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

internal class MaterialViewModel(private val repo: HubRepository, context: Context) : ViewModel() {
    // Only the process Application context is retained; never an Activity or View.
    @SuppressLint("StaticFieldLeak")
    private val app = context.applicationContext
    private val draftLock = Mutex()
    var rows by mutableStateOf<List<JSONObject>>(emptyList()); private set
    var page by mutableStateOf("list")
    var editor by mutableStateOf<MaterialEditor?>(null); private set
    var selected by mutableStateOf<JSONObject?>(null); private set
    var conflict by mutableStateOf<JSONObject?>(null); private set
    var notice by mutableStateOf(""); private set
    var busy by mutableStateOf(false); private set
    var hasDraft by mutableStateOf(false); private set
    var draftSaved by mutableStateOf(true); private set
    var refs by mutableStateOf<List<String>>(emptyList()); private set
    private var revision = 0L
    private var activeContext = repo.state.value.contextId

    fun contextChanged(value: String) {
        if (activeContext == value) return
        activeContext = value; revision++; editor = null; selected = null; conflict = null; rows = emptyList(); page = "list"; hasDraft = false; refs = emptyList()
    }
    fun load() = work(false) { rows = repo.snapshots("material"); hasDraft = repo.draft(MATERIAL_DRAFT) != null }
    private fun work(lock: Boolean = true, block: suspend () -> Unit) = viewModelScope.launch {
        if (lock && busy) return@launch
        if (lock) busy = true
        try { block() } catch (e: Exception) {
            if (e is HubException && e.status == 409) conflict = e.detail?.optJSONObject("current")
            notice = e.message ?: "操作未完成，请检查连接后核对。"
        } finally { if (lock) busy = false }
    }
    fun showMessage(text: String) { notice = text }
    fun newEntry(kind: String) = work {
        require(!hasDraft) { "请先恢复并处理已有本机草稿，再新建资料。" }
        editor = MaterialEditor(kind = kind, contextId = activeContext); page = "edit"; persist(editor!!)
    }
    fun edit(snapshot: JSONObject) = work {
        require(!hasDraft) { "请先恢复并处理已有本机草稿。" }
        editor = MaterialEditor.from(snapshot).copy(contextId = activeContext); page = "edit"; persist(editor!!)
    }
    fun restore() = work { editor = repo.draft(MATERIAL_DRAFT)?.let(MaterialEditor::restore); if (editor != null) page = "edit" }
    fun change(value: MaterialEditor) {
        editor = value; draftSaved = false
        val ticket = ++revision
        viewModelScope.launch {
            try { persist(value); if (ticket == revision) draftSaved = true }
            catch (_: Exception) { notice = "本机草稿保存失败，请保留当前页面重试。" }
        }
    }
    private suspend fun persist(value: MaterialEditor) = draftLock.withLock { repo.saveDraft(MATERIAL_DRAFT, value.stored(), value.contextId); hasDraft = true }
    fun saveLocal() = work { editor?.let { persist(it) }; draftSaved = true; notice = "已保存到本机，尚未提交服务器。" }
    fun discard() = work {
        val localFile = editor?.localFile
        draftLock.withLock { repo.deleteDraft(MATERIAL_DRAFT, editor?.contextId ?: activeContext) }
        cleanupLocal(localFile); editor = null; hasDraft = false; page = "list"; notice = "已删除这份本机草稿。"
    }
    fun save() = work {
        val value = editor ?: return@work
        persist(value)
        val result = repo.command("/materials/commands", "POST", value.command(), value.contextId)
        val saved = result.getJSONObject("material")
        require(saved.getString("id") == value.id && saved.getLong("version") == value.version + 1) { "保存回执与资料不匹配，请保留原请求核对。" }
        draftLock.withLock { repo.deleteDraft(MATERIAL_DRAFT, value.contextId) }
        cleanupLocal(value.localFile); editor = null; hasDraft = false; selected = saved; page = "detail"; rows = repo.snapshots("material")
        notice = "已保存到服务器。"
    }
    fun open(snapshot: JSONObject) { selected = snapshot; page = "detail"; refs = emptyList() }
    fun delete() = work {
        val s = selected ?: return@work
        repo.command("/materials/commands", "POST", json("request_id" to newId(), "material_id" to s.getString("id"), "base_version" to s.getLong("version"), "operation" to json("type" to "delete")), activeContext)
        rows = repo.snapshots("material"); selected = null; page = "list"; notice = "资料已删除，历史与独立草稿保留。"
    }
    fun dismissConflict() { conflict = null }
    fun resolveReferences() = work {
        val links = selected?.getJSONObject("data")?.getJSONArray("links")?.objects().orEmpty()
        refs = links.map { link ->
            val result = repo.get("/references?kind=${link.getString("kind")}&id=${link.getString("id")}").optJSONObject("item")
            result?.let { "${it.getString("title")} · ${it.getString("detail")}" } ?: "${link.getString("kind")}:${link.getString("id")} · 当前不可用"
        }
    }
    fun chooseFile(uri: Uri) = work {
        val value = editor ?: return@work
        val f = withContext(Dispatchers.IO) {
            val resolver = app.contentResolver
            var name = "文件"
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c -> if (c.moveToFirst()) name = c.getString(0) }
            require(name.isNotBlank() && validLine(name, 255) && name !in setOf(".", "..") && name.none { it == '/' || it == '\\' }) { "文件名不符合要求。" }
            val dir = File(app.filesDir, "material-staging").apply { mkdirs() }
            val file = File(dir, newId())
            val digest = MessageDigest.getInstance("SHA-256")
            var length = 0L
            try {
                resolver.openInputStream(uri)!!.use { input -> file.outputStream().use { output ->
                    val buffer = ByteArray(32768)
                    while (true) { val n = input.read(buffer); if (n < 0) break; length += n; require(length <= 33554432L) { "单文件最多 32 MiB。" }; digest.update(buffer, 0, n); output.write(buffer, 0, n) }
                } }
            } catch (e: Exception) { file.delete(); throw e }
            val hash = digest.digest().joinToString("") { "%02x".format(it) }
            Triple(file.name, json("hash" to hash, "bytes" to length, "filename" to name, "content_type" to (resolver.getType(uri) ?: "application/octet-stream")).toString(), name)
        }
        editor = value.copy(staged = f.first, localFile = f.first, file = f.second, title = value.title.ifBlank { f.third }); persist(editor!!); cleanupLocal(value.localFile)
        notice = "文件已保存到本机。联网后点击上传文件，再明确保存条目。"
    }
    fun uploadFile() = work {
        val value = editor ?: return@work
        val staging = value.staged ?: return@work
        require(validId(staging))
        val bytes = withContext(Dispatchers.IO) { File(app.filesDir, "material-staging/$staging").readBytes() }
        val expected = JSONObject(value.file!!)
        val result = repo.upload("/materials/blobs", bytes, expectedContext = value.contextId)
        require(result.getString("hash") == expected.getString("hash") && result.getLong("bytes") == bytes.size.toLong()) { "文件回执校验失败。" }
        editor = value.copy(staged = null); persist(editor!!)
        notice = "文件内容已上传，请核对元数据后保存资料条目。"
    }
    private suspend fun cleanupLocal(name: String?) {
        if (name != null && validId(name)) withContext(Dispatchers.IO) { File(app.filesDir, "material-staging/$name").delete() }
    }
    suspend fun downloaded(): File {
        val f = selected!!.getJSONObject("data").getJSONObject("file")
        val hash = f.getString("hash")
        require(Regex("[0-9a-f]{64}").matches(hash))
        return withContext(Dispatchers.IO) {
            val dir = File(app.cacheDir, "shared/$hash").apply { mkdirs() }
            val target = File(dir, f.getString("filename").replace(Regex("[\\\\/\\p{Cntrl}]"), "_"))
            fun valid(bytes: ByteArray): Boolean = bytes.size.toLong() == f.getLong("bytes") && MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) } == hash
            if (!target.exists() || !valid(target.readBytes())) {
                val bytes = repo.download("/materials/blobs/$hash")
                require(valid(bytes)) { "下载文件长度或 SHA-256 不符。" }
                target.writeBytes(bytes)
            }
            target
        }
    }
    fun export(uri: Uri) = work { val file = downloaded(); withContext(Dispatchers.IO) { app.contentResolver.openOutputStream(uri, "wt")!!.use { out -> file.inputStream().use { it.copyTo(out) } } }; notice = "文件已导出。" }
    companion object {
        fun factory(repo: HubRepository, context: Context) = object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST") override fun <T : ViewModel> create(modelClass: Class<T>): T = MaterialViewModel(repo, context) as T
        }
    }
}
