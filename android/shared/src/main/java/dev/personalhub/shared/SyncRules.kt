package dev.personalhub.shared

import org.json.JSONArray
import org.json.JSONObject
import java.math.BigDecimal

/** Module sequence numbers are ordered, never assumed contiguous. */
internal object SyncRules {
    val timeTypes = setOf("todo", "event", "series", "project", "todo_series")
    fun allowed(scope: String, type: String) = if (scope == "time") type in timeTypes else scope == type
    fun page(scope: String, page: JSONObject, cursor: Long, prior: Map<String, JSONObject>): Map<String, JSONObject> {
        check(page.getString("sync_scope") == scope && page.exactLong("module_sync_protocol") == 1L)
        val next = page.exactLong("next_cursor")
        val high = page.exactLong("high_watermark")
        check(cursor >= 0 && next >= cursor && high >= next)
        val more = page.getBoolean("has_more")
        check(more == (next < high))
        val changes = page.getJSONArray("changes")
        val staged = LinkedHashMap<String, JSONObject>()
        var sequence = cursor
        changes.objects().forEach { change ->
            val currentSequence = change.exactLong("sequence")
            check(currentSequence > sequence && currentSequence <= next)
            sequence = currentSequence
            val type = change.getString("entity_type")
            check(allowed(scope, type))
            val snapshot = change.getJSONObject(type)
            validate(type, snapshot)
            val key = "$type:" + snapshot.getString("id")
            val previous = staged[key] ?: prior[key]
            check(snapshot.exactLong("version") == (previous?.exactLong("version") ?: 0L) + 1L)
            staged[key] = snapshot
        }
        if (more) check(next > cursor)
        return staged
    }
    fun validate(type: String, s: JSONObject) {
        check(s.getString("id").matches(Regex("[A-Za-z0-9_-]{1,64}")))
        check(s.exactLong("version") > 0)
        val deleted = s.getBoolean("deleted")
        if (type == "todo") {
            if (!deleted) {
                check(s.get("title") is String && s.get("completed") is Boolean)
                s.optJSONArray("extra_plans")?.objects()?.forEach { plan(it) }
                s.optJSONObject("plan")?.let { plan(it) }
            }
            return
        }
        if (deleted) { check(s.isNull("data")); return }
        val data = s.getJSONObject("data")
        when (type) {
            "finance" -> {
                check(s.getString("kind") in setOf("account","transaction","budget","bill_plan","bill_period"))
                check(data.getString("type") == s.getString("kind"))
                money(data)
            }
            "material" -> {
                check(s.getString("kind") in setOf("note","file","bookmark"))
                data.getString("title"); data.getString("content"); data.getJSONArray("tags"); data.getJSONArray("links")
            }
            "mail" -> {
                check(s.getString("kind") in setOf("account","folder","message","draft","operation"))
                if (s.getString("kind") != "account") data.getString("account_id")
            }
            "vault" -> {
                check(s.getString("kind") in setOf("header", "item"))
                check(data.exactLong("format") == 1L)
                data.getString("vault_id"); data.getString("key_id")
                if (s.getString("kind") == "header") {
                    data.getJSONObject("kdf"); data.getJSONObject("wrap")
                } else {
                    data.getString("revision_id"); data.getString("iv"); data.getString("ciphertext")
                }
            }
            "project", "todo_series" -> data.getString("title")
            "event" -> { data.getString("title"); data.getJSONObject("time") }
            "series" -> { data.getJSONObject("event"); data.getJSONObject("rule"); data.getJSONArray("exceptions") }
            else -> throw HubException("invalid_baseline")
        }
    }
    private fun plan(p: JSONObject) { p.getString("start_at"); p.getString("end_at"); p.getString("time_zone") }
    private fun money(value: Any?) {
        when (value) {
            is JSONArray -> (0 until value.length()).forEach { money(value.get(it)) }
            is JSONObject -> value.keys().forEach { key ->
                val item = value.get(key)
                if (key in setOf("initial", "amount", "limit")) {
                    check(item is String && item.matches(Regex("-?[0-9]+(\\.[0-9]{1,8})?")))
                    BigDecimal(item).movePointRight(8).longValueExact()
                } else money(item)
            }
        }
    }
    /** Check relationships only after the full page ending the baseline has been staged. */
    fun links(scope: String, snapshots: Map<String, JSONObject>) {
        fun active(type: String, id: String): JSONObject {
            val row = snapshots["$type:$id"] ?: throw HubException("incomplete_links")
            check(!row.getBoolean("deleted"))
            return row
        }
        val live = snapshots.values.filter { !it.getBoolean("deleted") }
        if (scope == "time") {
            snapshots.filterKeys { it.startsWith("todo:") }.values.forEach { t ->
                t.optJSONObject("source")?.let { source ->
                    val series = snapshots["todo_series:" + source.getString("series_id")]
                    check(series != null && series.exactLong("version") >= source.exactLong("series_version"))
                }
            }
            snapshots.forEach { (key, row) ->
                if (row.getBoolean("deleted")) return@forEach
                val type = key.substringBefore(':')
                if (type !in setOf("todo", "project", "todo_series")) return@forEach
                val relation = if (type == "todo") row.optJSONObject("relations") else row.getJSONObject("data").optJSONObject("relations")
                if (relation != null) {
                    relation.stringOrNull("primary_project_id")?.let { active("project", it) }
                    relation.optJSONArray("project_ids")?.let { ids -> (0 until ids.length()).forEach { active("project", ids.getString(it)) } }
                    relation.stringOrNull("parent_id")?.let { active("todo", it) }
                }
                if (type == "todo" || type == "project") {
                    val seen = mutableSetOf(row.getString("id"))
                    var parent = if (type == "todo") relation?.stringOrNull("parent_id") else row.getJSONObject("data").stringOrNull("parent_id")
                    while (parent != null) {
                        check(seen.add(parent))
                        val p = active(type, parent)
                        parent = if (type == "todo") p.optJSONObject("relations")?.stringOrNull("parent_id") else p.getJSONObject("data").stringOrNull("parent_id")
                    }
                }
            }
        }
        if (scope == "finance") {
            val endpoints = live.filter { it.getString("kind") == "account" }.flatMap {
                it.getJSONObject("data").getJSONArray("currencies").objects().map { c -> c.getString("id") }
            }.toSet()
            live.forEach { row ->
                val data = row.getJSONObject("data")
                if (row.getString("kind") == "transaction") listOf("from","to").forEach { leg ->
                    data.optJSONObject(leg)?.let { check(it.getString("endpoint") in endpoints) }
                }
                if (row.getString("kind") == "bill_period") {
                    check(snapshots["finance:" + data.getString("plan_id")]?.getString("kind") == "bill_plan")
                    val handling = data.getJSONObject("handling")
                    if (handling.getString("status") == "confirmed") check(snapshots["finance:" + handling.getString("transaction_id")]?.getString("kind") == "transaction")
                }
            }
        }
        if (scope == "mail") live.filter { it.getString("kind") != "account" }.forEach { row ->
            val data = row.getJSONObject("data")
            val account = data.getString("account_id")
            check(active("mail", account).getString("kind") == "account")
            if (row.getString("kind") == "message") data.getJSONArray("folder_ids").let { ids ->
                (0 until ids.length()).forEach {
                    val folder = active("mail", ids.getString(it))
                    check(folder.getString("kind") == "folder" && folder.getJSONObject("data").getString("account_id") == account)
                }
            }
            if (row.getString("kind") == "draft") data.stringOrNull("source_message_id")?.let {
                val source = active("mail", it)
                check(source.getString("kind") == "message" && source.getJSONObject("data").getString("account_id") == account)
            }
        }
        if (scope == "vault") live.filter { it.getString("kind") == "item" }.forEach { item ->
            val header = active("vault", "vault-header").getJSONObject("data")
            val data = item.getJSONObject("data")
            check(header.getString("vault_id") == data.getString("vault_id") && header.getString("key_id") == data.getString("key_id"))
        }
    }
}
