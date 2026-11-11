package dev.personalhub.shared

import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID

fun json(vararg values: Pair<String, Any?>): JSONObject = JSONObject().apply {
    values.forEach { (key, value) -> put(key, value ?: JSONObject.NULL) }
}
fun newId(): String = UUID.randomUUID().toString()
fun JSONObject.exactLong(key: String): Long = when (val value = get(key)) {
    is Long -> value
    is Int -> value.toLong()
    else -> throw HubException("invalid_integer")
}
fun JSONArray.objects(): List<JSONObject> = (0 until length()).map { getJSONObject(it) }
fun JSONObject.copyJson(): JSONObject = JSONObject(toString())
fun JSONObject.stringOrNull(key: String): String? = if (isNull(key)) null else getString(key)
class HubException(val code: String, val status: Int = 0, val detail: JSONObject? = null) : Exception(errorText(code))
fun errorText(code: String): String = when (code) {
    "network" -> "连接失败，已保留本机内容。"
    "unauthorized" -> "会话已到期，请用原安装身份重新登录。"
    "baseline_required" -> "本模块基线尚未完整确认，请先同步。"
    "sync_protocol_upgrade_required", "module_sync_protocol_upgrade_required" -> "App 与服务器同步版本不一致，写入已暂停。请升级到兼容版本后重新同步；本机内容与原请求保留。"
    "pending_request" -> "有尚待核对的请求，请先到状态详情处理。"
    "sync_generation_mismatch", "client_context_unavailable" -> "服务端接入状态已变化。旧草稿和请求已保留，请核对后明确重新接入。"
    "cursor_ahead" -> "服务器进度领先本机，不能跳过数据。请保留本机内容并核对。"
    "invalid_response", "invalid_write_receipt" -> "服务器回执不完整，原请求仍然保留，尚待核对。"
    "version_conflict", "conflict_remote_changed" -> "对象已有更新，请在冲突处理页明确选择。"
    "offline_save_draft" -> "当前离线，请保存本机草稿，联网后明确提交。"
    "old_context" -> "这是旧身份或旧世代的保留内容，不能在当前连接中提交。"
    else -> "操作未完成（$code）。本机草稿与待核对请求已保留。"
}
