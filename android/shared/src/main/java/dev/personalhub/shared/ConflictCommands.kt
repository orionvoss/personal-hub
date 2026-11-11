package dev.personalhub.shared

import org.json.JSONArray
import org.json.JSONObject

internal object ConflictCommands {
    fun canAdopt(c: JSONObject): Boolean {
        val kind = c.getString("entity_type")
        if (kind == "vault") return false
        val local = c.optJSONObject("local") ?: return false
        val operation = c.getJSONObject("command").getJSONObject("operation")
        if (kind == "mail" && operation.getString("type") !in setOf("create_draft","replace_draft","delete_draft","annotate","update_account")) return false
        if (c.optJSONObject("current")?.optBoolean("deleted") != true) return true
        if (local.optBoolean("deleted") || local.has("candidate_kind")) return false
        return when (kind) {
            "todo" -> !local.has("source")
            "event", "project", "material" -> true
            "mail" -> local.optString("kind") == "draft"
            "finance" -> local.optString("kind") in setOf("transaction", "budget") &&
                local.optJSONObject("data")?.optString("kind") != "adjustment"
            else -> false
        }
    }
    fun candidate(c: JSONObject, decision: String, recreate: Boolean): JSONObject {
        check(canAdopt(c))
        val kind = c.getString("entity_type")
        val command = c.getJSONObject("command").copyJson()
        val local = c.getJSONObject("local")
        val current = c.optJSONObject("current")
        command.put("request_id", decision)
        command.put("base_version", if (recreate) 0 else current?.exactLong("version") ?: 0)
        if (kind == "todo" && !local.optBoolean("deleted")) {
            val recurring = local.has("source")
            val operation = json("type" to if (recreate) "create_scheduled" else if (recurring) "set_recurring_details" else "set_scheduled_details",
                "title" to local.getString("title"), "completed" to local.getBoolean("completed"),
                "completed_at" to local.opt("completed_at"), "deadline" to local.opt("deadline"),
                "plan" to local.opt("plan"), "extra_plans" to (local.optJSONArray("extra_plans") ?: JSONArray()),
                "relations" to local.opt("relations"))
            if (recurring) operation.put("skipped", local.optBoolean("skipped"))
            command.put("operation", operation)
        }
        if (recreate) {
            val idKey = mapOf("todo" to "todo_id", "event" to "event_id", "project" to "project_id",
                "material" to "material_id", "mail" to "mail_object_id", "finance" to "id")[kind] ?: error("unsupported recreate")
            command.put(idKey, newId())
            when (kind) {
                "event", "project" -> command.put("operation", json("type" to "create", "data" to local.getJSONObject("data")))
                "material" -> command.put("operation", json("type" to "create", "kind" to local.getString("kind"), "data" to local.getJSONObject("data")))
                "mail" -> command.put("operation", json("type" to "create_draft", "data" to local.getJSONObject("data")))
            }
        }
        return command
    }
}
