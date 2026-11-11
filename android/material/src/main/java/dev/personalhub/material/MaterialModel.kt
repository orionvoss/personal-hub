package dev.personalhub.material

import dev.personalhub.shared.json
import dev.personalhub.shared.newId
import org.json.JSONArray
import org.json.JSONObject
import java.net.URI

internal const val MATERIAL_DRAFT = "material.editor"
internal val materialKinds = linkedMapOf("note" to "笔记", "file" to "文件", "bookmark" to "书签")
internal val linkKinds = setOf("todo", "project", "event", "finance", "mail", "material")
internal fun JSONArray.objects(): List<JSONObject> = (0 until length()).map { getJSONObject(it) }
internal fun JSONArray.strings(): List<String> = (0 until length()).map { getString(it) }
internal fun JSONObject.stringOrNull(key: String): String? = if (isNull(key)) null else getString(key)
internal fun String.bytes() = toByteArray(Charsets.UTF_8).size
internal fun validLine(value: String, max: Int) = value.bytes() <= max && value.none { it.isISOControl() }
internal fun validId(value: String) = Regex("[A-Za-z0-9_-]{1,64}").matches(value)

internal data class MaterialEditor(
    val id: String = newId(), val kind: String = "note", val version: Long = 0,
    val title: String = "", val collection: String = "", val content: String = "",
    val tags: String = "", val links: String = "", val url: String = "",
    val file: String? = null, val staged: String? = null,
    val original: String? = null, val contextId: String = "", val localFile: String? = null
) {
    fun data(): JSONObject {
        val tagList = tags.lines().map(String::trim).filter(String::isNotBlank)
        val refs = links.lines().filter(String::isNotBlank).map { line ->
            val parts = line.trim().split(':', limit = 2)
            require(parts.size == 2 && parts[0] in linkKinds && validId(parts[1])) { "关联使用 类型:对象ID，每行一项。" }
            json("kind" to parts[0], "id" to parts[1])
        }
        require(title.trim().isNotEmpty() && validLine(title.trim(), 256)) { "请填写标题（最多 256 字节）。" }
        require(validLine(collection.trim(), 128)) { "分类最多 128 字节，不能包含控制字符。" }
        require(content.bytes() <= 65536 && '\u0000' !in content) { "正文最多 64 KiB，不能包含空字符。" }
        require(tagList.size <= 32 && tagList.toSet().size == tagList.size && tagList.all { validLine(it, 64) }) { "标签每行一项，最多 32 个，不可重复。" }
        require(refs.size <= 32 && refs.map { it.toString() }.toSet().size == refs.size) { "关联最多 32 个，不可重复。" }
        val uri = if (kind == "bookmark") runCatching { URI(url.trim()) }.getOrNull() else null
        require(kind != "bookmark" || (url.bytes() <= 4096 && validLine(url, 4096) && uri?.scheme in setOf("http", "https") && !uri?.host.isNullOrBlank() && uri?.userInfo == null)) { "书签请输入不含用户名或密码的 HTTP / HTTPS 网址。" }
        val f = file?.let(::JSONObject)
        require(kind != "file" || (f != null && staged == null)) { "请先上传所选文件，再保存文件条目。" }
        if (kind == "file" && f != null) {
            val name = f.getString("filename")
            require(Regex("[0-9a-f]{64}").matches(f.getString("hash")) && f.getLong("bytes") in 0L..33554432L) { "文件哈希或大小无效。" }
            require(name.isNotBlank() && validLine(name, 255) && name !in setOf(".", "..") && name.none { it == '/' || it == '\\' }) { "文件名不能包含路径或控制字符，最多 255 字节。" }
            require(f.getString("content_type").isNotBlank() && validLine(f.getString("content_type"), 255)) { "请填写有效文件类型说明。" }
        }
        return json("title" to title.trim(), "collection" to collection.trim(), "tags" to JSONArray(tagList), "links" to JSONArray(refs), "content" to content,
            "url" to if (kind == "bookmark") url.trim() else null, "file" to if (kind == "file") f else null)
    }
    fun stored(): JSONObject = json("id" to id, "kind" to kind, "version" to version, "title" to title, "collection" to collection,
        "content" to content, "tags" to tags, "links" to links, "url" to url, "file" to file, "staged" to staged, "original" to original, "context_id" to contextId, "local_file" to localFile)
    fun command(): JSONObject = json("request_id" to newId(), "material_id" to id, "base_version" to version,
        "operation" to if (version == 0L) json("type" to "create", "kind" to kind, "data" to data()) else json("type" to "replace", "data" to data()))
    companion object {
        fun restore(v: JSONObject) = MaterialEditor(v.getString("id"), v.getString("kind"), v.getLong("version"), v.getString("title"), v.getString("collection"),
            v.getString("content"), v.getString("tags"), v.getString("links"), v.getString("url"), v.stringOrNull("file"), v.stringOrNull("staged"), v.stringOrNull("original"), v.optString("context_id"), v.stringOrNull("local_file"))
        fun from(s: JSONObject): MaterialEditor {
            val d = s.getJSONObject("data")
            return MaterialEditor(s.getString("id"), s.getString("kind"), s.getLong("version"), d.getString("title"), d.getString("collection"), d.getString("content"),
                d.getJSONArray("tags").strings().joinToString("\n"), d.getJSONArray("links").objects().joinToString("\n") { "${it.getString("kind")}:${it.getString("id")}" },
                d.optString("url").takeUnless { it == "null" } ?: "", d.optJSONObject("file")?.toString(), null, s.toString())
        }
    }
}

internal fun filterMaterials(rows: List<JSONObject>, kind: String, query: String, collection: String, tag: String): List<JSONObject> {
    fun lower(s: String) = s.map { if (it in 'A'..'Z') it.lowercaseChar() else it }.joinToString("")
    val q = lower(query.trim())
    return rows.filter { s ->
        if (s.optBoolean("deleted")) false else {
            val d = s.getJSONObject("data")
            (kind.isEmpty() || s.getString("kind") == kind) && (collection.isEmpty() || d.getString("collection") == collection) &&
                (tag.isEmpty() || tag in d.getJSONArray("tags").strings()) && (q.isEmpty() || lower(listOf(d.getString("title"), d.getString("content"),
                    d.getString("collection"), d.optString("url"), d.optJSONObject("file")?.optString("filename") ?: "", d.getJSONArray("tags").strings().joinToString(" ")).joinToString(" ")).contains(q))
        }
    }.sortedBy { it.getString("id") }
}
