package dev.personalhub.mail

import android.content.Context
import android.text.Html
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
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONArray
import org.json.JSONObject
import java.net.URLEncoder

internal class MailViewModel(val repo: HubRepository, context: Context) : ViewModel() {
    val files = MailFiles(context.applicationContext, repo)
    private val draftLock = Mutex()
    private var revision = 0L
    private var activeContext = repo.state.value.contextId
    var rows by mutableStateOf<List<JSONObject>>(emptyList()); private set
    var tab by mutableStateOf("messages")
    var page by mutableStateOf("home")
    var busy by mutableStateOf(false); private set
    var notice by mutableStateOf(""); private set
    var hasDraft by mutableStateOf(false); private set
    var draftSaved by mutableStateOf(true); private set
    var editor by mutableStateOf<MailEditor?>(null); private set
    var selected by mutableStateOf<JSONObject?>(null); private set
    var content by mutableStateOf<JSONObject?>(null); private set
    var conflict by mutableStateOf<JSONObject?>(null); private set
    var accountId by mutableStateOf(""); private set
    var query by mutableStateOf(""); private set
    var folderId by mutableStateOf(""); private set
    var onlyUnread by mutableStateOf(false); private set
    var archived by mutableStateOf(false); private set
    var messageRows by mutableStateOf<List<JSONObject>>(emptyList()); private set
    var next by mutableStateOf<String?>(null); private set
    var localMore by mutableStateOf(false); private set
    var listChanged by mutableStateOf(false); private set
    var offlineList by mutableStateOf(false); private set
    var config by mutableStateOf<JSONObject?>(null); private set
    var cloudAccount by mutableStateOf<JSONObject?>(null); private set
    var cloudChoices by mutableStateOf<List<JSONObject>>(emptyList()); private set
    var hostedAccount by mutableStateOf<JSONObject?>(null); private set
    private var cloudTicket: String? = null
    private var listTicket = 0L
    private var detailTicket = 0L
    private var localResult = emptyList<JSONObject>()
    val accounts get() = objects("account")
    fun objects(kind: String) = rows.filter { !it.optBoolean("deleted") && it.getString("kind") == kind }
    fun account(id: String) = accounts.firstOrNull { it.getString("id") == id }
    fun accountLabel(id: String) = account(id)?.getJSONObject("data")?.getString("label") ?: "未知邮箱"
    fun isCloud(id: String) = account(id)?.getJSONObject("data")?.getString("provider") == "cloud_mail"
    fun isGmail(id: String) = account(id)?.getJSONObject("data")?.getString("provider") == "gmail"
    fun isHosted(id: String) = account(id)?.getJSONObject("data")?.getString("provider") == "hosted"
    fun showMessage(value: String) { notice = value }
    fun work(block: suspend () -> Unit) = viewModelScope.launch {
        if (busy) return@launch
        busy = true
        try { block() } catch (e: Exception) {
            if (e is HubException && e.status == 409 && e.code == "version_conflict") conflict = e.detail?.optJSONObject("current")
            notice = when { e is HubException && e.code == "mail_list_changed" -> "列表已经变化，请点击刷新从最新邮件重新开始。"
                e is HubException && e.code.startsWith("mail_") -> mailErrorText(e.code)
                else -> e.message ?: "操作未完成，请核对状态后重试。" }
        } finally { busy = false }
    }
    fun contextChanged(value: String) {
        if (activeContext == value) return
        activeContext = value; revision++; listTicket++; detailTicket++; editor = null; selected = null; content = null; conflict = null
        rows = emptyList(); messageRows = emptyList(); accountId = ""; page = "home"; hasDraft = false; next = null; localMore = false
        cloudTicket = null; cloudChoices = emptyList(); cloudAccount = null; hostedAccount = null
    }
    fun load() = viewModelScope.launch {
        try {
            rows = repo.snapshots("mail")
            hasDraft = repo.draft(MAIL_DRAFT) != null
            if (accountId.isEmpty()) accountId = repo.preference("mail.account").orEmpty().takeIf { id -> accounts.any { it.getString("id") == id } } ?: ""
            if (accountId.isNotEmpty() && account(accountId) == null) accountId = ""
        } catch (e: Exception) { notice = e.message ?: "本机副本读取失败。" }
    }
    fun chooseAccount(id: String) { accountId = id; folderId = ""; invalidateList(); viewModelScope.launch { repo.setPreference("mail.account", id) } }
    fun changeQuery(value: String) { query = value; invalidateList() }
    fun chooseFolder(value: String) { folderId = value; invalidateList() }
    fun filterUnread(value: Boolean) { onlyUnread = value; invalidateList() }
    fun filterArchived(value: Boolean) { archived = value; invalidateList() }
    private fun invalidateList() { ++listTicket; next = null; localMore = false; listChanged = true }
    private fun matches(s: JSONObject, bodyText: String = ""): Boolean {
        val d = s.getJSONObject("data")
        return (accountId.isEmpty() || d.getString("account_id") == accountId) && (folderId.isEmpty() || folderId in d.getJSONArray("folder_ids").strings()) &&
            (!onlyUnread || !d.getBoolean("is_read")) && d.getJSONObject("local").getBoolean("archived") == archived &&
            (query.isBlank() || asciiLower(listOf(bodyText, d.getString("subject"), d.optJSONObject("from")?.toString() ?: "", d.getJSONArray("to").toString(), d.getJSONArray("cc").toString(), d.optJSONArray("bcc")?.toString().orEmpty(), d.getJSONArray("reply_to").toString(), d.getJSONObject("local").getJSONArray("tags").strings().joinToString(" ")).joinToString(" ")).contains(asciiLower(query.trim())))
    }
    private suspend fun localMessages(): List<JSONObject> {
        val selectedRows = mutableListOf<JSONObject>()
        for (s in objects("message")) {
            val cached = if (query.isBlank()) null else repo.cached("/mail/messages/${s.getString("id")}/content")
            val body = cached?.takeIf { it.getJSONObject("mail").getLong("version") == s.getLong("version") }?.optJSONObject("content")
            val text = body?.optString("text").orEmpty().ifBlank { body?.optString("html")?.let { Html.fromHtml(it.replace(Regex("(?is)<(script|style|iframe|object|embed)[^>]*>.*?</\\1\\s*>"), "").replace(Regex("(?is)<img[^>]*>"), ""), Html.FROM_HTML_MODE_LEGACY).toString() }.orEmpty() }
            if (matches(s, text)) selectedRows += s
        }
        return orderMessages(selectedRows, accounts)
    }
    private suspend fun startOfflinePage() {
        localResult = localMessages(); messageRows = localResult.take(25); localMore = localResult.size > 25
        offlineList = true; next = null; listChanged = false
        notice = "离线副本：搜索已同步摘要和版本匹配的已下载正文；未下载内容需要联网。"
    }
    fun messages(more: Boolean = false) = work {
        val ticket = ++listTicket
        if (!repo.state.value.connected || (more && offlineList)) {
            if (!more || !offlineList) localResult = localMessages()
            val count = if (more && offlineList) messageRows.size + 25 else 25
            messageRows = localResult.take(count); localMore = localResult.size > count; next = null; offlineList = true; listChanged = false
            notice = "离线副本：搜索摘要与版本匹配的已下载正文；附件按需获取。"
            return@work
        }
        val args = mutableListOf("limit=25", "archived=$archived")
        fun arg(k: String, v: String) { if (v.isNotBlank()) args += "$k=${URLEncoder.encode(v, "UTF-8")}" }
        arg("account_id", accountId); arg("folder_id", folderId); arg("q", query); if (onlyUnread) args += "is_read=false"
        if (more) next?.let { arg("after", it) }
        try {
            val response = repo.get("/mail/messages?${args.joinToString("&")}")
            if (ticket != listTicket) return@work
            if (repo.state.value.offline) {
                localResult = localMessages(); messageRows = localResult.take(25); localMore = localResult.size > 25
                offlineList = true; next = null; notice = "连接中断，已从本机副本重新开始。"; listChanged = false; return@work
            }
            val items = response.getJSONArray("items").objects()
            messageRows = if (more) messageRows + items else items
            next = if (response.getBoolean("has_more")) response.getString("next_after") else null
            offlineList = false; localMore = false; listChanged = false
        } catch (e: HubException) {
            if (e.code == "network") { startOfflinePage(); return@work }
            if (e.code == "mail_list_changed") { next = null; listChanged = true }; throw e
        }
    }
    fun openMessage(s: JSONObject) {
        selected = s; content = null; page = "message"
        val ticket = ++detailTicket
        work {
            val result = repo.get("/mail/messages/${s.getString("id")}/content")
            if (ticket != detailTicket || selected?.getString("id") != s.getString("id")) return@work
            require(result.getJSONObject("mail").getLong("version") == s.getLong("version")) { "邮件已更新，请刷新列表后重新打开。" }
            content = result.getJSONObject("content")
        }
    }
    fun plainBody(): String {
        val c = content ?: return ""
        if (c.optString("text").isNotBlank()) return c.optString("text")
        val safe = c.optString("html").replace(Regex("(?is)<(script|style|iframe|object|embed)[^>]*>.*?</\\1\\s*>"), "").replace(Regex("(?is)<img[^>]*>"), "")
        return Html.fromHtml(safe, Html.FROM_HTML_MODE_LEGACY).toString().replace("\uFFFC", "")
    }
    private suspend fun begin(value: MailEditor) { require(!hasDraft) { "请先恢复并处理已有本机写信草稿。" }; editor = value.copy(contextId = activeContext); persist(editor!!); page = "compose" }
    fun newDraft() = work { require(accounts.isNotEmpty()) { "请先添加来源邮箱。" }; begin(MailEditor(account = accountId.ifEmpty { accounts.first().getString("id") })) }
    fun editDraft(s: JSONObject) = work { begin(MailEditor.from(s)) }
    fun reply(mode: String) = work {
        val s = selected ?: return@work
        require(mode != "reply_all" || !isCloud(s.getJSONObject("data").getString("account_id"))) { "此来源不支持回复全部。" }
        val e = MailEditor.reply(s, mode, plainBody(), account(s.getJSONObject("data").getString("account_id"))?.getJSONObject("data")?.nullString("address"))
        begin(e)
        if (mode == "forward" && JSONArray(e.attachments).length() != s.getJSONObject("data").getJSONArray("attachments").length()) notice = "部分附件未完整保存或超过发件限制，未加入转发，请核对附件列表。"
    }
    fun independent(op: JSONObject) = work {
        val d = op.getJSONObject("data")
        require(d.getString("state") == "conflict")
        begin(MailEditor.fromData(d.getJSONObject("frozen_draft")).copy(mode = "new", source = null))
        notice = "已打开独立新邮件编辑器；原远端草稿和冲突仍保留，尚未保存或发送。"
    }
    fun redraftHostedFailure(op: JSONObject) = work {
        val d = op.getJSONObject("data")
        require(isHosted(d.getString("account_id")) && d.getString("state") in setOf("failed", "unknown"))
        begin(MailEditor.fromData(d.getJSONObject("frozen_draft")).copy(mode = "new", source = null, to = "", cc = "", bcc = ""))
        notice = "已另建本机草稿并清空收件人。请根据原操作和退信，只填写需要重新投递的地址；部分收件人可能已经收到。"
    }
    fun restoreDraft() = work { editor = repo.draft(MAIL_DRAFT)?.let(MailEditor::restore); if (editor != null) page = "compose" }
    private suspend fun persist(value: MailEditor) = draftLock.withLock { repo.saveDraft(MAIL_DRAFT, value.stored(), value.contextId); hasDraft = true }
    fun change(value: MailEditor) {
        editor = value; draftSaved = false; val ticket = ++revision
        viewModelScope.launch { try { persist(value); if (ticket == revision) draftSaved = true } catch (_: Exception) { notice = "本机草稿保存失败，请保留页面并重试。" } }
    }
    fun saveLocal() = work { editor?.let { persist(it) }; draftSaved = true; notice = "已保存到本机；未保存服务器草稿，未发送。" }
    fun discardLocal() = work { val staged = JSONArray(editor?.localFiles ?: "[]").strings(); draftLock.withLock { repo.deleteDraft(MAIL_DRAFT, editor?.contextId ?: activeContext) }; files.discardStaged(staged); editor = null; hasDraft = false; page = "home" }
    private suspend fun saveDraftInternal(): JSONObject {
        val value = editor ?: error("没有编辑中的草稿")
        persist(value)
        val data = value.data()
        require(!isCloud(value.account) || (data.getJSONArray("cc").length() == 0 && data.getJSONArray("bcc").length() == 0 && value.mode != "reply_all")) { "cloud-mail 不支持抄送、密送和回复全部。" }
        val body = json("request_id" to newId(), "base_version" to value.version, "data" to data)
        if (value.version == 0L) body.put("id", value.id)
        val saved = repo.command(if (value.version == 0L) "/mail/drafts" else "/mail/drafts/${value.id}", if (value.version == 0L) "POST" else "PUT", body, value.contextId).getJSONObject("mail")
        require(saved.getString("id") == value.id && saved.getLong("version") == value.version + 1) { "草稿回执不匹配，请保留请求核对。" }
        editor = MailEditor.from(saved).copy(contextId = value.contextId); persist(editor!!); files.discardStaged(JSONArray(value.localFiles).strings()); rows = repo.snapshots("mail"); return saved
    }
    fun saveServer() = work { val expectedContext = editor?.contextId ?: activeContext; saveDraftInternal(); draftLock.withLock { repo.deleteDraft(MAIL_DRAFT, expectedContext) }; hasDraft = false; editor = null; page = "home"; tab = "drafts"; notice = "已保存 Hub 草稿，未发送。" }
    fun send(remoteSave: Boolean = false) = work {
        val e = editor ?: return@work
        val d = e.data()
        require(remoteSave || d.getJSONArray("to").length() + d.getJSONArray("cc").length() + d.getJSONArray("bcc").length() > 0) { "发送前请填写收件人。" }
        if (!remoteSave) require(objects("operation").none { op ->
            val action = op.getJSONObject("data").getJSONObject("action")
            action.optString("type") == "send" && action.optString("draft_id") == e.id && action.optLong("draft_version") == e.version
        }) { "这份草稿版本已有发送操作，请到操作页核对或使用明确的再次发送。" }
        val saved = saveDraftInternal()
        val action = json("type" to if (remoteSave) "save_draft" else "send", "draft_id" to saved.getString("id"), "draft_version" to saved.getLong("version"))
        if (!remoteSave) { action.put("retry_of", JSONObject.NULL); action.put("duplicate_warning_ack", false) }
        queueInternal(e.account, action, true, e.contextId)
        draftLock.withLock { repo.deleteDraft(MAIL_DRAFT, e.contextId) }; hasDraft = false; editor = null; page = "home"; tab = "operations"
    }
    suspend fun queueInternal(account: String, action: JSONObject, execute: Boolean, expectedContext: String = activeContext): JSONObject {
        val op = repo.command("/mail/operations", "POST", json("request_id" to newId(), "id" to newId(), "base_version" to 0L, "account_id" to account, "action" to action, "confirm" to true), expectedContext).getJSONObject("mail")
        if (execute) executeInternal(op, expectedContext)
        rows = repo.snapshots("mail")
        notice = if (execute) "已明确启动操作，请在操作记录核对结果。" else "已排队，尚未执行。"
        return op
    }
    private suspend fun executeInternal(op: JSONObject, expectedContext: String = activeContext) {
        repo.command("/mail/operations/${op.getString("id")}/execute", "POST", json("request_id" to newId(), "base_version" to op.getLong("version"), "confirm" to true), expectedContext)
    }
    fun queue(account: String, action: JSONObject, execute: Boolean = true) = work { queueInternal(account, action, execute); tab = "operations"; page = "home" }
    fun execute(op: JSONObject) = work { executeInternal(op); rows = repo.snapshots("mail"); notice = "操作已启动，请刷新核对结果。" }
    fun resolve(op: JSONObject, resolution: String) = work {
        repo.command("/mail/operations/${op.getString("id")}/resolve", "POST", json("request_id" to newId(), "base_version" to op.getLong("version"), "resolution" to resolution, "confirm" to true))
        rows = repo.snapshots("mail"); notice = "核对结果已保存，没有再次发送邮件。"
    }
    fun retry(op: JSONObject) = work {
        val d = op.getJSONObject("data"); val a = d.getJSONObject("action")
        queueInternal(d.getString("account_id"), json("type" to "send", "draft_id" to a.getString("draft_id"), "draft_version" to a.getLong("draft_version"), "retry_of" to op.getString("id"), "duplicate_warning_ack" to (d.getString("state") == "unknown")), true)
    }
    fun deleteDraft(s: JSONObject) = work {
        repo.command("/mail/drafts/${s.getString("id")}", "DELETE", json("request_id" to newId(), "base_version" to s.getLong("version")))
        rows = repo.snapshots("mail"); notice = "Hub 草稿已删除，原邮箱草稿和发送操作保持。"
    }
    fun organize(tags: String, links: String, archive: Boolean) = work {
        val s = selected ?: return@work
        val fields = MailEditor(account = s.getJSONObject("data").getString("account_id"), tags = tags, links = links).data()
        val result = repo.command("/mail/messages/${s.getString("id")}/local", "PUT", json("request_id" to newId(), "base_version" to s.getLong("version"), "local" to json("tags" to fields.getJSONArray("tags"), "links" to fields.getJSONArray("links"), "archived" to archive)))
        selected = result.getJSONObject("mail"); rows = repo.snapshots("mail"); notice = "本地整理已保存到服务器。"
    }
    fun loadConfig() = work { config = repo.get("/mail/config") }
    fun saveAccount(id: String?, version: Long, provider: String, origin: String, label: String, enabled: Boolean) = work {
        require(label.isNotBlank() && validLine(label.trim(), 256)) { "请填写邮箱名称（最多 256 字节）。" }
        val body = json("request_id" to newId(), "base_version" to version, "label" to label.trim())
        if (id == null) { body.put("id", newId()); body.put("provider", provider); body.put("config_id", if (provider in setOf("graph", "gmail", "hosted")) provider else origin) } else body.put("enabled", enabled)
        repo.command(if (id == null) "/mail/accounts" else "/mail/accounts/$id", if (id == null) "POST" else "PUT", body)
        rows = repo.snapshots("mail"); page = "home"; tab = "accounts"; notice = "账户设置已保存，请授权后同步原邮箱。"
    }
    suspend fun authorizationUrl(s: JSONObject): String = repo.post("/mail/accounts/${s.getString("id")}/oauth/start", json("return_to" to "android_mail")).getString("authorization_url")
    fun authorizationReturned() = work {
        repo.synchronize(); rows = repo.snapshots("mail"); tab = "accounts"; page = "home"
        notice = "已返回邮件，账户状态已从服务器更新，请查看邮箱的连接结果。"
    }
    fun disconnect(s: JSONObject) = work {
        repo.command("/mail/commands", "POST", json("request_id" to newId(), "mail_object_id" to s.getString("id"),
            "base_version" to s.getLong("version"), "operation" to json("type" to "disconnect_account")))
        rows = repo.snapshots("mail")
        notice = "已移除此连接的服务器授权。已有邮件、草稿及未知发送记录保留。"
    }
    fun openHosted(s: JSONObject) = work {
        config = repo.get("/mail/config"); hostedAccount = s; page = "hosted"
    }
    fun closeHosted() { hostedAccount = null; page = "home" }
    fun provisionHosted(address: String) = work {
        val opened = hostedAccount ?: return@work
        val s = account(opened.getString("id")) ?: opened
        require(s.getJSONObject("data").isNull("remote_id")) { "此连接已拥有邮箱地址，请核对现有连接。" }
        repo.command("/mail/accounts/${s.getString("id")}/hosted/provision", "POST", json(
            "request_id" to newId(), "base_version" to s.getLong("version"), "address" to address))
        closeHosted(); repo.synchronize(); rows = repo.snapshots("mail")
        notice = "自建邮箱地址已创建，访问身份保存在服务器。请明确同步并核对邮箱状态。"
    }
    fun authorizeHosted(address: String, password: String) = work {
        val id = hostedAccount?.getString("id") ?: return@work
        repo.post("/mail/accounts/$id/hosted/authorize", json("address" to address, "password" to password))
        closeHosted(); repo.synchronize(); rows = repo.snapshots("mail")
        notice = "自建邮箱已连接；请明确同步邮箱内容。"
    }
    fun openCloud(s: JSONObject) { cloudAccount = s; cloudTicket = null; cloudChoices = emptyList(); page = "cloud" }
    fun closeCloud() { cloudTicket = null; cloudChoices = emptyList(); cloudAccount = null; page = "home" }
    fun cloudLogin(email: String, password: String) = work {
        val id = cloudAccount?.getString("id") ?: return@work
        val result = repo.post("/mail/accounts/$id/cloud/authorize", json("email" to email, "password" to password))
        cloudTicket = result.getString("ticket"); cloudChoices = result.getJSONArray("accounts").objects()
    }
    fun cloudSelect(remoteId: String) = work {
        val id = cloudAccount?.getString("id") ?: return@work
        repo.post("/mail/accounts/$id/cloud/select", json("ticket" to (cloudTicket ?: error("请重新授权")), "remote_account_id" to remoteId))
        closeCloud(); repo.synchronize(); rows = repo.snapshots("mail"); notice = "邮箱授权已保存，请明确同步原邮箱。"
    }
    fun refresh() = work { repo.synchronize(); rows = repo.snapshots("mail"); notice = "已更新服务器副本。" }
    fun dismissConflict() { conflict = null }
    companion object {
        fun factory(repo: HubRepository, context: Context) = object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST") override fun <T : ViewModel> create(modelClass: Class<T>): T = MailViewModel(repo, context) as T
        }
    }
}
