package dev.personalhub.shared

import android.content.Context
import androidx.room.Room
import androidx.room.withTransaction
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

data class HubState(
    val connected: Boolean = false, val baselineReady: Boolean = false,
    val syncing: Boolean = false, val offline: Boolean = false,
    val status: String = "请连接你的 Personal Hub", val revision: Long = 0,
    val pending: Boolean = false, val contextId: String = "", val origin: String = ""
)

/** One instance per Application; each APK has its own sandbox, Room and Keystore. */
class HubRepository(context: Context, val scope: String) {
    internal val db = Room.databaseBuilder(context.applicationContext, HubDatabase::class.java, "hub-$scope.db").build()
    internal val dao = db.dao()
    internal val http = HubHttp()
    private val secure = CredentialStore()
    private val mutex = Mutex()
    internal var connection: ConnectionInfo? = null
    private var initialized = false
    private val mutableState = MutableStateFlow(HubState())
    val state: StateFlow<HubState> = mutableState.asStateFlow()
    init { require(scope in setOf("time","finance","material","mail","vault")) }
    internal fun publish(change: (HubState) -> HubState) { mutableState.value = change(mutableState.value) }
    internal suspend fun <T> locked(block: suspend () -> T): T = withContext(Dispatchers.IO) {
        mutex.withLock {
            initializeUnsafe()
            try { block() } catch (error: Exception) {
                val code = (error as? HubException)?.code ?: "local_operation_failed"
                invalidateBaseline(error)
                val hasPending = dao.pending() != null
                publish { it.copy(status = errorText(code),
                    offline = it.offline || code == "network",
                    connected = it.connected && code !in setOf("unauthorized", "client_context_unavailable", "sync_generation_mismatch"),
                    pending = hasPending) }
                throw error
            }
        }
    }
    internal suspend fun invalidateBaseline(error: Exception) {
        if ((error as? HubException)?.code in setOf("baseline_required", "sync_generation_mismatch", "cursor_ahead",
                "sync_protocol_upgrade_required", "module_sync_protocol_upgrade_required")) {
            // Close the live gate before disk access, then keep it closed across process restart.
            publish { it.copy(baselineReady = false) }
            dao.putMeta(LocalMeta("baselineReady", "false"))
        }
    }
    private suspend fun initializeUnsafe() {
        if (initialized) return
        connection = dao.meta("credentials")?.let { ConnectionInfo.parse(JSONObject(secure.open(it))) }
        val own = connection
        val ready = dao.meta("baselineReady") == "true"
        val hasPending = dao.pending() != null
        publish { it.copy(connected = own?.token?.isNotEmpty() == true, origin = own?.origin ?: "",
            contextId = own?.contextId ?: "", baselineReady = ready,
            pending = hasPending, status = if (own == null) "请连接你的 Personal Hub" else "本机副本；等待核对连接") }
        initialized = true
    }
    suspend fun initialize() {
        locked { }
        if (state.value.connected) try { synchronize() } catch (_: Exception) { /* Already shown, no writes retried. */ }
    }
    internal suspend fun persistConnection(value: ConnectionInfo) {
        dao.putMeta(LocalMeta("credentials", secure.seal(value.toJson().toString())))
        connection = value
        publish { it.copy(origin = value.origin, contextId = value.contextId, connected = value.token.isNotEmpty()) }
    }
    internal fun requireConnection(): ConnectionInfo = connection?.takeIf { it.token.isNotEmpty() } ?: throw HubException("unauthorized", 401)

    suspend fun login(origin: String, accessKey: String, reattach: Boolean = false) = locked {
        val normalized = HubHttp.origin(origin)
        val previous = connection
        val switching = reattach && previous != null
        if (previous != null && previous.origin != normalized && !reattach) throw HubException("origin_changed_requires_reattach")
        val own = if (switching) {
            // Freeze enrollment separately. Failed authentication never replaces the active installation.
            val retained = dao.meta("enrollment")?.let { ConnectionInfo.parse(JSONObject(secure.open(it))) }
            (retained?.takeIf { it.origin == normalized } ?: ConnectionInfo(normalized, newId(), CredentialStore.secret())).also {
                dao.putMeta(LocalMeta("enrollment", secure.seal(it.toJson().toString())))
            }
        } else {
            if (previous == null) persistConnection(ConnectionInfo(normalized, newId(), CredentialStore.secret()))
            connection!!
        }
        val result = http.jsonRequest(own, "/auth/login", "POST",
            json("access_key" to accessKey, "program" to true, "sync_scope" to scope,
                "client" to json("id" to own.clientId, "secret" to own.clientSecret)).toString(), login = true)
        val returned = result.getJSONObject("client")
        check(returned.getString("id") == own.clientId && returned.getString("secret") == own.clientSecret)
        check(result.getString("sync_scope") == scope)
        HubProtocol.requireModule(result)
        val authenticated = own.copy(token = result.getString("session_token"))
        if (switching) {
            val sealed = secure.seal(authenticated.toJson().toString())
            db.withTransaction {
                val snapshots = JSONArray(dao.allSnapshots().map { json("type" to it.entityType, "snapshot" to JSONObject(it.payload)) })
                dao.archive(LocalArchive(newId(), json("credentials" to dao.meta("credentials"),
                    "cursor" to (dao.meta("cursor") ?: "0"), "snapshots" to snapshots).toString(), System.currentTimeMillis()))
                dao.pending()?.let { dao.updateRequest(it.copy(state = "archived")) }
                dao.clearSnapshots(); dao.clearCaches()
                dao.putMeta(LocalMeta("cursor", "0")); dao.putMeta(LocalMeta("ackPending", "false"))
                dao.putMeta(LocalMeta("baselineReady", "false"))
                dao.putMeta(LocalMeta("credentials", sealed))
                dao.removeMeta("enrollment")
            }
            // Publish only after Room confirms the entire replacement transaction.
            connection = authenticated
            publish { it.copy(connected = true, origin = authenticated.origin, contextId = authenticated.contextId,
                baselineReady = false, pending = false, revision = it.revision + 1) }
        } else persistConnection(authenticated)
        synchronizeUnsafe()
    }

    suspend fun logout() = locked {
        val own = connection
        if (own?.token?.isNotEmpty() == true) {
            try { http.jsonRequest(own, "/auth/logout", "POST", "{}") } catch (_: Exception) { }
            persistConnection(own.copy(token = ""))
        }
        publish { it.copy(connected = false, offline = false, status = "已退出；本机草稿、身份与待核对请求保留") }
    }

    suspend fun synchronize() = locked { synchronizeUnsafe() }
    suspend fun get(path: String): JSONObject = locked {
        val own = requireConnection()
        try {
            val result = http.jsonRequest(own, path)
            if (cacheable(path)) {
                dao.putCache(CachedQuery(own.contextId, path, result.toString(), System.currentTimeMillis()))
                trimContentCache(own.contextId)
            }
            publish { it.copy(offline = false) }
            result
        } catch (error: HubException) {
            if (error.code == "network" && cacheable(path)) {
                val cached = dao.cache(own.contextId, path)
                if (cached != null && cachedVersionMatches(path, cached.payload)) {
                    publish { it.copy(offline = true, status = "离线副本；日期与内容以最近同步为准") }
                    return@locked JSONObject(cached.payload)
                }
            }
            throw error
        }
    }

    /** Non-business, non-idempotent operations only. Never route a domain mutation here. */
    suspend fun post(path: String, body: JSONObject): JSONObject = locked {
        check(path == "/calendar/resolve-time" || Regex("/mail/accounts/[A-Za-z0-9_-]+/(oauth/start|cloud/authorize|cloud/select|hosted/authorize)").matches(path))
        if (path != "/calendar/resolve-time") checkWritable()
        http.jsonRequest(requireConnection(), path, "POST", body.toString())
    }
    suspend fun command(path: String, method: String, body: JSONObject, expectedContext: String = state.value.contextId): JSONObject = locked {
        if (expectedContext != state.value.contextId) throw HubException("old_context")
        if (dao.pending() != null) throw HubException("pending_request")
        checkWritable()
        val own = requireConnection()
        val frozen = body.toString()
        val id = body.optString("request_id", body.optString("decision_id"))
        check(id.matches(Regex("[A-Za-z0-9_-]{1,64}")))
        check(method in setOf("POST", "PUT", "DELETE"))
        val row = FrozenRequest(newId(), own.clientId, own.generation, path, method, frozen)
        dao.insertRequest(row) // Durable freeze completes before any network write.
        publish { it.copy(pending = true, status = "尚待核对") }
        sendFrozenUnsafe(row)
    }
    suspend fun retryPending(): JSONObject = locked {
        val row = dao.pending() ?: throw HubException("no_pending_request")
        checkWritable(allowPending = true)
        sendFrozenUnsafe(row)
    }
    internal suspend fun checkWritable(allowPending: Boolean = false) {
        requireConnection()
        if (!state.value.baselineReady) throw HubException("baseline_required")
        if (!allowPending && dao.pending() != null) throw HubException("pending_request")
        if (state.value.offline) throw HubException("offline_save_draft")
    }
    suspend fun snapshots(entityType: String): List<JSONObject> = locked {
        check(SyncRules.allowed(scope, entityType))
        dao.snapshots(entityType).map { JSONObject(it.payload) }
    }
    suspend fun saveDraft(key: String, data: JSONObject, expectedContext: String = state.value.contextId) = locked {
        if (expectedContext != state.value.contextId) throw HubException("old_context")
        val own = connection ?: throw HubException("unauthorized")
        dao.putDraft(LocalDraft(own.contextId, key, data.toString(), System.currentTimeMillis()))
        // Each editor reports its own saved draft; do not overwrite the server/connection status.
    }
    suspend fun draft(key: String): JSONObject? = locked {
        connection?.let { dao.draft(it.contextId, key)?.let { row -> JSONObject(row.payload) } }
    }
    suspend fun deleteDraft(key: String, expectedContext: String = state.value.contextId) = locked {
        if (expectedContext != state.value.contextId) throw HubException("old_context")
        connection?.let { dao.deleteDraft(it.contextId, key) }; Unit
    }
    suspend fun preference(key: String): String? = locked { dao.meta("preference:${connection?.contextId}:$key") }
    suspend fun setPreference(key: String, value: String) = locked {
        dao.putMeta(LocalMeta("preference:${connection?.contextId}:$key", value))
    }
    suspend fun upload(path: String, bytes: ByteArray, contentType: String = "application/octet-stream", expectedContext: String = state.value.contextId): JSONObject = locked {
        if (expectedContext != state.value.contextId) throw HubException("old_context")
        check((scope == "material" && path == "/materials/blobs") || (scope == "mail" && path == "/mail/blobs"))
        checkWritable()
        val maximum = if (scope == "material") 32 * 1024 * 1024 else 2 * 1024 * 1024
        require(bytes.size <= maximum)
        val result = JSONObject(http.request(requireConnection(), path, "POST", bytes, contentType).toString(Charsets.UTF_8))
        check(result.exactLong("bytes") == bytes.size.toLong())
        val hash = java.security.MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        check(result.getString("hash") == hash)
        result
    }
    suspend fun download(path: String): ByteArray = locked {
        check(path.matches(Regex("/(materials|mail)/blobs/[0-9a-f]{64}")))
        val bytes = http.request(requireConnection(), path, "GET")
        val hash = java.security.MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        check(hash == path.substringAfterLast('/'))
        bytes
    }
    suspend fun cached(path: String): JSONObject? = locked {
        val own = connection ?: return@locked null
        dao.cache(own.contextId, path)?.takeIf { cachedVersionMatches(path, it.payload) }?.let { JSONObject(it.payload) }
    }
    private suspend fun cachedVersionMatches(path: String, payload: String): Boolean {
        if (!path.matches(Regex("/mail/messages/[^/]+/content"))) return true
        val current = dao.snapshot("mail", path.split('/')[3]) ?: return false
        val cached = JSONObject(payload).optJSONObject("mail") ?: return false
        return cached.exactLong("version") == current.version && !JSONObject(current.payload).getBoolean("deleted")
    }
    suspend fun clearQueryCache() = locked {
        dao.clearCaches()
        publish { it.copy(status = "已清理查询缓存；草稿、同步副本、身份与请求保留") }
    }
    suspend fun retainedDrafts(): List<LocalDraft> = locked { dao.allDrafts() }
    suspend fun requestHistory(): List<FrozenRequest> = locked { dao.requests() }
    suspend fun retainedArchives(): List<LocalArchive> = locked { dao.archives() }
    private fun cacheable(path: String) = !path.startsWith("/sync/") && !path.startsWith("/devices/") &&
        !path.contains("/conflicts/") && !path.startsWith("/auth/") && !path.endsWith("/config")
    private suspend fun trimContentCache(context: String) {
        var bytes = 0
        var count = 0
        for (row in dao.caches(context).filter { it.path.matches(Regex("/mail/messages/[^/]+/content")) }) {
            bytes += row.payload.toByteArray(Charsets.UTF_8).size; count++
            if (count > 20 || bytes > 8 * 1024 * 1024) dao.deleteCache(context, row.path)
        }
    }
}
