package dev.personalhub.mail

import dev.personalhub.shared.json
import dev.personalhub.shared.newId
import org.json.JSONArray
import org.json.JSONObject
import java.time.OffsetDateTime

internal const val MAIL_DRAFT = "mail.compose"
internal fun JSONArray.objects(): List<JSONObject> = (0 until length()).map { getJSONObject(it) }
internal fun JSONArray.strings(): List<String> = (0 until length()).map { getString(it) }
internal fun JSONObject.nullString(key: String): String? = if (isNull(key)) null else getString(key)
internal fun String.bytes() = toByteArray(Charsets.UTF_8).size
internal fun validLine(s: String, max: Int) = s.bytes() <= max && s.none(Char::isISOControl)
internal fun validId(s: String) = Regex("[A-Za-z0-9_-]{1,64}").matches(s)
internal fun asciiLower(s: String) = s.map { if (it in 'A'..'Z') it.lowercaseChar() else it }.joinToString("")
internal val actionNames = mapOf("sync" to "同步原邮箱", "send" to "发送邮件", "save_draft" to "保存原邮箱草稿", "set_read" to "修改已读状态", "move" to "移动邮件", "delete" to "删除原邮箱邮件")
internal val operationNames = mapOf("queued" to "等待明确执行", "in_flight" to "正在执行", "accepted" to "原邮箱已接受，未确认送达", "confirmed" to "已核对完成", "failed" to "失败", "unknown" to "外部结果未知，禁止自动重发", "conflict" to "原邮箱内容变化，需要核对", "cancelled" to "已取消")
internal val accountNames = mapOf("ready" to "可连接", "authorization_required" to "等待授权", "expired" to "授权过期", "error" to "连接错误", "disconnected" to "未连接")

internal data class MailTime(val source: String?, val label: String)
internal fun messageTime(d: JSONObject, account: JSONObject?): MailTime {
    val address = account?.optJSONObject("data")?.nullString("address")
    val outgoing = !address.isNullOrBlank() && asciiLower(d.optJSONObject("from")?.optString("address") ?: "") == asciiLower(address)
    val first = d.nullString(if (outgoing) "sent_at" else "received_at")
    val fallback = d.nullString(if (outgoing) "received_at" else "sent_at")
    return MailTime(first ?: fallback, if (first == null && fallback == null) "无时间" else if (outgoing == (first != null)) "已发" else "收件")
}
internal fun displayMailTime(value: String?): String {
    if (value == null) return "无"
    return runCatching {
        val instant = exactInstant(value)
        val local = java.time.Instant.ofEpochSecond(instant.second).atZone(java.time.ZoneId.of("Asia/Hong_Kong"))
        val seconds = if (instant.nano >= 1_000_000_000L) "60" else local.second.toString().padStart(2, '0')
        val fraction = (instant.nano % 1_000_000_000L).toString().padStart(9, '0').trimEnd('0')
        local.format(java.time.format.DateTimeFormatter.ofPattern("uuuu-MM-dd HH:mm:")) + seconds + if (fraction.isEmpty()) " 香港" else ".$fraction 香港"
    }.getOrDefault(value)
}
internal data class ExactInstant(val second: Long, val nano: Long) : Comparable<ExactInstant> {
    override fun compareTo(other: ExactInstant): Int = compareValuesBy(this, other, ExactInstant::second, ExactInstant::nano)
}
internal fun exactInstant(value: String): ExactInstant {
    val m = Regex("^(.*[Tt ]\\d{2}:\\d{2}:)(\\d{2})(?:\\.(\\d+))?([Zz]|[+-]\\d{2}:\\d{2})$").matchEntire(value) ?: error("邮件时间格式无法排序")
    val leap = m.groupValues[2] == "60"
    val seconds = OffsetDateTime.parse((m.groupValues[1] + if (leap) "59" else m.groupValues[2]) .replace('t', 'T').replace(' ', 'T') + m.groupValues[4].uppercase()).toEpochSecond()
    val nanos = m.groupValues[3].padEnd(9, '0').take(9).toLong() + if (leap) 1_000_000_000L else 0L
    return ExactInstant(seconds, nanos)
}
internal fun orderMessages(rows: List<JSONObject>, accounts: List<JSONObject>): List<JSONObject> {
    val byId = accounts.associateBy { it.getString("id") }
    return rows.map { s -> s to messageTime(s.getJSONObject("data"), byId[s.getJSONObject("data").getString("account_id")]).source?.let(::exactInstant) }
        .sortedWith { a, b -> when { a.second == null && b.second != null -> 1; a.second != null && b.second == null -> -1
            a.second != null && b.second != null && a.second != b.second -> b.second!!.compareTo(a.second!!)
            else -> a.first.getString("id").compareTo(b.first.getString("id")) } }.map { it.first }
}
internal fun formatAddresses(a: JSONArray): String = a.objects().joinToString("\n") { if (it.getString("name").isEmpty()) it.getString("address") else "${it.getString("name")} <${it.getString("address")}>" }
internal fun parseAddresses(text: String): JSONArray = JSONArray(text.lines().map(String::trim).filter(String::isNotEmpty).map { line ->
    val m = Regex("^(.*?)\\s*<([^<>]+)>$").matchEntire(line)
    val name = m?.groupValues?.get(1)?.trim() ?: ""
    val address = m?.groupValues?.get(2)?.trim() ?: line
    require(validLine(name, 256) && validLine(address, 320) && address.contains('@') && address.none(Char::isWhitespace)) { "每行填写一个邮箱，可使用 姓名 <邮箱>。" }
    json("name" to name, "address" to address)
})

internal data class MailEditor(
    val id: String = newId(), val version: Long = 0, val original: String? = null,
    val account: String = "", val mode: String = "new", val source: String? = null,
    val to: String = "", val cc: String = "", val bcc: String = "", val subject: String = "", val body: String = "",
    val tags: String = "", val links: String = "", val attachments: String = "[]",
    val originalData: String? = null, val contextId: String = "", val localFiles: String = "[]"
) {
    fun data(): JSONObject {
        val previous = originalData?.let(::JSONObject)
        fun addresses(field: String, value: String): JSONArray {
            val old = previous?.optJSONArray(field)
            return if (old != null && formatAddresses(old) == value) JSONArray(old.toString()) else parseAddresses(value)
        }
        val t = addresses("to", to); val c = addresses("cc", cc); val b = addresses("bcc", bcc)
        require(t.length() + c.length() + b.length() <= 100) { "收件、抄送和密送合计最多 100 个地址。" }
        require(validLine(subject, 1024)) { "主题最多 1024 字节，不能包含控制字符。" }
        require(body.bytes() <= 65536 && '\u0000' !in body) { "正文最多 64 KiB。" }
        require(validId(account)) { "请选择来源邮箱。" }
        val tagValues = tags.lines().map(String::trim).filter(String::isNotEmpty)
        require(tagValues.size <= 32 && tagValues.toSet().size == tagValues.size && tagValues.all { validLine(it, 64) }) { "标签最多 32 个，每行一项且不重复。" }
        val refs = links.lines().filter(String::isNotBlank).map { line ->
            val pair = line.trim().split(':', limit = 2)
            require(pair.size == 2 && pair[0] in setOf("todo", "project", "event", "finance", "mail", "material") && validId(pair[1])) { "关联使用 类型:对象ID，每行一项。" }
            json("kind" to pair[0], "id" to pair[1])
        }
        require(refs.size <= 32 && refs.map { it.toString() }.toSet().size == refs.size) { "关联最多 32 个，不可重复。" }
        val files = JSONArray(attachments).objects()
        require(files.size <= 10 && files.all { !it.has("local_file") && it.getLong("bytes") <= 2097152L }) { "附件最多 10 个，每个 2 MiB；请先上传本机附件。" }
        return json("account_id" to account, "mode" to mode, "source_message_id" to source, "to" to t, "cc" to c, "bcc" to b,
            "subject" to subject, "body_text" to body, "attachments" to JSONArray(files), "tags" to JSONArray(tagValues), "links" to JSONArray(refs))
    }
    fun stored() = json("id" to id, "version" to version, "original" to original, "account" to account, "mode" to mode, "source" to source,
        "to" to to, "cc" to cc, "bcc" to bcc, "subject" to subject, "body" to body, "tags" to tags, "links" to links, "attachments" to attachments, "original_data" to originalData, "context_id" to contextId, "local_files" to localFiles)
    companion object {
        fun restore(s: JSONObject) = MailEditor(s.getString("id"), s.getLong("version"), s.nullString("original"), s.getString("account"), s.getString("mode"), s.nullString("source"),
            s.getString("to"), s.getString("cc"), s.getString("bcc"), s.getString("subject"), s.getString("body"), s.getString("tags"), s.getString("links"), s.getString("attachments"), s.nullString("original_data"), s.optString("context_id"), s.optString("local_files", "[]"))
        fun from(s: JSONObject): MailEditor = fromData(s.getJSONObject("data")).copy(id = s.getString("id"), version = s.getLong("version"), original = s.toString())
        fun fromData(d: JSONObject) = MailEditor(account = d.getString("account_id"), mode = d.getString("mode"), source = d.nullString("source_message_id"), to = formatAddresses(d.getJSONArray("to")),
            cc = formatAddresses(d.getJSONArray("cc")), bcc = formatAddresses(d.getJSONArray("bcc")), subject = d.getString("subject"), body = d.getString("body_text"),
            tags = d.getJSONArray("tags").strings().joinToString("\n"), links = d.getJSONArray("links").objects().joinToString("\n") { "${it.getString("kind")}:${it.getString("id")}" }, attachments = d.getJSONArray("attachments").toString(), originalData = d.toString())
        fun reply(message: JSONObject, mode: String, text: String, own: String?): MailEditor {
            val d = message.getJSONObject("data")
            val outgoing = !own.isNullOrBlank() && asciiLower(d.optJSONObject("from")?.optString("address").orEmpty()) == asciiLower(own)
            val replyTargets = if (outgoing) d.getJSONArray("to") else d.getJSONArray("reply_to").takeIf { it.length() > 0 } ?: JSONArray().apply { d.optJSONObject("from")?.let(::put) }
            val to = if (mode == "forward") JSONArray() else JSONArray(replyTargets.objects().filter { asciiLower(it.getString("address")) != asciiLower(own.orEmpty()) })
            val seen = to.objects().map { asciiLower(it.getString("address")) }.toMutableSet()
            val cc = if (mode == "reply_all") JSONArray((d.getJSONArray("to").objects() + d.getJSONArray("cc").objects()).filter { val key = asciiLower(it.getString("address")); key != asciiLower(own ?: "") && seen.add(key) }) else JSONArray()
            val prefix = if (mode == "forward") "Fwd: " else "Re: "
            val subject = d.getString("subject").let { if (it.startsWith(prefix.trim(), true)) it else prefix + it }
            val files = if (mode == "forward") d.getJSONArray("attachments").objects().filter { it.getBoolean("complete") && !it.isNull("blob") && it.getLong("byte_length") <= 2097152L }.take(10).map { json("hash" to it.getString("blob"), "name" to it.getString("name"), "content_type" to it.getString("content_type"), "bytes" to it.getLong("byte_length")) } else emptyList()
            val data = json("account_id" to d.getString("account_id"), "mode" to mode, "source_message_id" to message.getString("id"), "to" to to, "cc" to cc, "bcc" to JSONArray(),
                "subject" to subject, "body_text" to "\n\n--- 原邮件 ---\n发件人：${d.optJSONObject("from")?.optString("address") ?: ""}\n主题：${d.getString("subject")}\n\n$text", "attachments" to JSONArray(files), "tags" to JSONArray(), "links" to JSONArray())
            return fromData(data)
        }
    }
}
