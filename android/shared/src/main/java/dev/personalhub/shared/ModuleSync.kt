package dev.personalhub.shared

import androidx.room.withTransaction
import org.json.JSONObject

internal suspend fun HubRepository.synchronizeUnsafe() {
    publish { it.copy(syncing = true, status = "同步中") }
    try {
        var own = requireConnection()
        suspend fun device(): JSONObject {
            val me = http.jsonRequest(own, "/devices/me", discovery = true)
            check(me.getString("device_id") == own.clientId)
            check(me.getString("sync_scope") == scope)
            HubProtocol.requireSync(me)
            HubProtocol.requireModule(me)
            val generation = me.getString("sync_generation")
            check(generation.matches(Regex("[0-9a-f]{64}")))
            if (own.generation.isNotEmpty() && own.generation != generation) throw HubException("sync_generation_mismatch")
            if (own.generation.isEmpty()) {
                own = own.copy(generation = generation)
                persistConnection(own)
            }
            return me
        }
        var me = device()
        var cursor = (dao.meta("cursor") ?: "0").toLong()
        if (me.exactLong("acknowledged_cursor") > cursor) throw HubException("cursor_ahead")
        suspend fun ack() {
            val result = http.jsonRequest(own, "/sync/modules/$scope/ack", "POST", json("cursor" to cursor).toString())
            check(result.exactLong("acknowledged_cursor") == cursor)
            dao.putMeta(LocalMeta("ackPending", "false"))
        }
        if (dao.meta("ackPending") == "true") {
            // Equality still needs an ACK for an empty page at cursor zero.
            ack()
        } else if (me.exactLong("acknowledged_cursor") < cursor) throw HubException("cursor_ahead")
        while (true) {
            val page = http.jsonRequest(own, "/sync/modules/$scope/changes?after=$cursor&limit=100")
            HubProtocol.requireModule(page)
            val prior = dao.allSnapshots().associate { "${it.entityType}:${it.id}" to JSONObject(it.payload) }
            val staged = try { SyncRules.page(scope, page, cursor, prior) }
                catch (_: Exception) { throw HubException("invalid_baseline") }
            if (!page.getBoolean("has_more")) {
                try { SyncRules.links(scope, prior + staged) }
                catch (_: Exception) { throw HubException("incomplete_links") }
            }
            val next = page.exactLong("next_cursor")
            db.withTransaction {
                dao.putSnapshots(staged.map { (key, snapshot) ->
                    StoredSnapshot(key.substringBefore(':'), snapshot.getString("id"), snapshot.exactLong("version"), snapshot.toString())
                })
                dao.putMeta(LocalMeta("cursor", next.toString()))
                dao.putMeta(LocalMeta("ackPending", "true"))
                dao.putMeta(LocalMeta("baselineReady", "false"))
            }
            cursor = next
            publish { it.copy(baselineReady = false) }
            ack()
            if (!page.getBoolean("has_more")) break
        }
        me = device()
        check(me.exactLong("acknowledged_cursor") == cursor)
        if (me.getBoolean("baseline_required")) throw HubException("baseline_required")
        dao.putMeta(LocalMeta("baselineReady", "true"))
        val hasPending = dao.pending() != null
        publish { it.copy(connected = true, baselineReady = true, offline = false, revision = it.revision + 1,
            pending = hasPending, status = if (hasPending) "尚待核对；原请求已保留" else "已同步到服务器") }
    } catch (error: Exception) {
        // A successful write may catch its follow-up sync error; persist the gate here as well.
        invalidateBaseline(error)
        throw error
    } finally { publish { it.copy(syncing = false) } }
}
