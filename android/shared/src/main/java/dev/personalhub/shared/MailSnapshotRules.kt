package dev.personalhub.shared

import org.json.JSONArray
import org.json.JSONObject

/** A truncated but valid JSON reply must never release a frozen mail request or complete a page. */
internal object MailSnapshotRules {
    fun validate(kind: String, data: JSONObject) {
        when (kind) {
            "account" -> {
                check(data.getString("provider") in setOf("graph", "gmail", "hosted", "cloud_mail"))
                strings(data, "config_id", "label", "status")
                boolean(data, "enabled")
                nullableStrings(data, "remote_id", "address", "error", "last_sync_at")
            }
            "folder" -> {
                strings(data, "account_id", "remote_id", "display_name")
                nullableStrings(data, "parent_remote_id")
                boolean(data, "remote_missing")
            }
            "message" -> message(data)
            "draft" -> draft(data)
            "operation" -> {
                strings(data, "account_id", "phase", "actor_id")
                check(data.getString("state") in setOf("queued", "in_flight", "accepted", "confirmed", "failed", "unknown", "conflict", "cancelled"))
                action(data.getJSONObject("action"))
                check(data.has("frozen_draft") && data.has("base_message"))
                if (!data.isNull("frozen_draft")) draft(data.getJSONObject("frozen_draft"))
                if (!data.isNull("base_message")) message(data.getJSONObject("base_message"))
                nullableStrings(data, "remote_draft_id", "error")
                stringArray(data.getJSONArray("remote_ids"))
            }
            else -> error("Unsupported mail object")
        }
    }
    private fun strings(data: JSONObject, vararg names: String) = names.forEach { check(data.get(it) is String) }
    private fun nullableStrings(data: JSONObject, vararg names: String) = names.forEach { check(data.has(it)); if (!data.isNull(it)) check(data.get(it) is String) }
    private fun boolean(data: JSONObject, name: String) { check(data.get(name) is Boolean) }
    private fun stringArray(array: JSONArray) { (0 until array.length()).forEach { check(array.get(it) is String) } }
    private fun address(data: JSONObject) = strings(data, "name", "address")
    private fun addresses(array: JSONArray) = array.objects().forEach(::address)
    private fun links(array: JSONArray) = array.objects().forEach { strings(it, "kind", "id") }
    private fun blob(data: JSONObject) { check(data.getString("hash").matches(Regex("[0-9a-f]{64}"))); check(data.exactLong("bytes") >= 0) }
    private fun message(data: JSONObject) {
        strings(data, "account_id", "remote_id", "subject")
        nullableStrings(data, "remote_revision", "received_at", "sent_at", "content_error")
        if (data.has("thread_id") && !data.isNull("thread_id")) strings(data, "thread_id")
        stringArray(data.getJSONArray("folder_ids"))
        check(data.has("from")); if (!data.isNull("from")) address(data.getJSONObject("from"))
        listOf("to", "cc", "reply_to").forEach { addresses(data.getJSONArray(it)) }
        if (data.has("bcc")) addresses(data.getJSONArray("bcc"))
        listOf("is_read", "is_draft", "remote_missing", "content_complete").forEach { boolean(data, it) }
        listOf("body", "raw", "mime").forEach { check(data.has(it)); if (!data.isNull(it)) blob(data.getJSONObject(it)) }
        data.getJSONArray("attachments").objects().forEach {
            strings(it, "remote_id", "name", "content_type"); nullableStrings(it, "blob", "reference_url")
            check(it.exactLong("byte_length") >= 0); boolean(it, "complete")
        }
        val local = data.getJSONObject("local")
        stringArray(local.getJSONArray("tags")); links(local.getJSONArray("links")); boolean(local, "archived")
    }
    private fun draft(data: JSONObject) {
        strings(data, "account_id", "mode", "subject", "body_text"); nullableStrings(data, "source_message_id")
        listOf("to", "cc", "bcc").forEach { addresses(data.getJSONArray(it)) }
        stringArray(data.getJSONArray("tags")); links(data.getJSONArray("links"))
        data.getJSONArray("attachments").objects().forEach { blob(it); strings(it, "name", "content_type") }
    }
    private fun action(data: JSONObject) {
        when (data.getString("type")) {
            "sync" -> Unit
            "send", "save_draft" -> { strings(data, "draft_id"); check(data.exactLong("draft_version") > 0) }
            "set_read", "move", "delete" -> {
                strings(data, "message_id"); check(data.exactLong("source_version") > 0)
                if (data.getString("type") == "move") strings(data, "folder_id")
                if (data.getString("type") == "set_read") boolean(data, "is_read")
            }
            else -> error("Unsupported mail action")
        }
    }
}
