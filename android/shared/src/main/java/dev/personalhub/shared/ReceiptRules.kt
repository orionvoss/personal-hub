package dev.personalhub.shared

import org.json.JSONObject
import java.security.MessageDigest

internal object ReceiptRules {
    fun valid(request: FrozenRequest, result: JSONObject): Boolean = try {
        validate(request, result); true
    } catch (_: Exception) { false }

    private fun validate(request: FrozenRequest, result: JSONObject) {
        val body = JSONObject(request.body)
        val segments = request.path.split('/').filter { it.isNotEmpty() }
        val area = segments.first()
        if (area in setOf("sync", "vault") && segments.getOrNull(1) == "conflicts") {
            check(result.getString("conflict_id") == segments[2])
            check(result.getString("decision_id") == body.getString("decision_id"))
            if (segments.last() == "decision") check(result.getBoolean("saved"))
            else result.getJSONObject("result")
            return
        }
        if (area == "todo-series" && segments.last() == "materialize") {
            val todo = result.getJSONObject("todo")
            val id = MessageDigest.getInstance("SHA-256")
                .digest(("personal-hub:todo-occurrence:v1\u0000" + segments[1] + "\u0000" + segments[3]).toByteArray(Charsets.UTF_8))
                .joinToString("") { "%02x".format(it) }
            SyncRules.validate("todo", todo)
            check(todo.getString("id") == id)
            check(todo.getJSONObject("source").getString("series_id") == segments[1])
            check(todo.getJSONObject("source").getString("nominal_date") == segments[3])
            if (result.optBoolean("existing")) {
                check(body.getString("action") == "open" && result.isNull("sequence"))
            } else {
                check(result.exactLong("sequence") > 0 && todo.exactLong("version") == 1L)
                check(todo.getJSONObject("source").exactLong("series_version") == body.exactLong("series_version"))
                check(todo.getBoolean("completed") == (body.getString("action") == "complete"))
                check(todo.optBoolean("skipped") == (body.getString("action") == "skip"))
            }
            return
        }
        if (area == "finance" && result.optBoolean("unchanged")) {
            check(body.getJSONObject("operation").getString("type") in setOf("adjust","end_bill"))
            check(result.isNull("finance") && result.isNull("sequence") && result.exactLong("reference_sequence") >= 0)
            return
        }
        val field = mapOf("todos" to "todo", "projects" to "project", "events" to "event",
            "event-series" to "series", "todo-series" to "todo_series", "finance" to "finance",
            "materials" to "material", "mail" to "mail", "vault" to "vault")[area] ?: error("unknown route")
        val expectedId = when (area) {
            "materials" -> body.getString("material_id")
            "finance" -> body.getString("id")
            "vault" -> if (segments[1] == "header") "vault-header" else body.optString("id", segments.getOrNull(2) ?: "")
            "mail" -> body.optString("mail_object_id", body.optString("id", segments.getOrNull(2) ?: ""))
            else -> body.optString("id", segments.getOrNull(1) ?: "")
        }
        val snapshot = result.getJSONObject(field)
        SyncRules.validate(field, snapshot)
        check(snapshot.getString("id") == expectedId)
        val operation = body.optJSONObject("operation")?.optString("type")
        val deleting = (request.method == "DELETE" && "instances" !in segments) || operation == "delete"
        if (operation != "adjust") check(snapshot.getBoolean("deleted") == deleting)
        check(snapshot.exactLong("version") == body.exactLong("base_version") + 1L)
        check(result.exactLong("sequence") > 0)
    }
}
