package dev.personalhub.material

import dev.personalhub.shared.json
import org.json.JSONArray
import org.junit.Assert.*
import org.junit.Test

class MaterialModelTest {
    @Test fun localFileCannotBeMistakenForUploadedMetadata() {
        val f = json("hash" to "a".repeat(64), "bytes" to 0L, "filename" to "空文件.txt", "content_type" to "text/plain").toString()
        val local = MaterialEditor(kind = "file", title = "文件", file = f, staged = "pending-file")
        assertThrows(IllegalArgumentException::class.java) { local.command() }
        val uploaded = local.copy(staged = null).command()
        assertEquals(0L, uploaded.getJSONObject("operation").getJSONObject("data").getJSONObject("file").getLong("bytes"))
        assertThrows(IllegalArgumentException::class.java) { local.copy(staged = null, file = json("hash" to "a".repeat(64), "bytes" to 1L, "filename" to "../secret", "content_type" to "text/plain").toString()).data() }
    }
    @Test fun utf8BoundsAndBookmarkCredentialsAreRejectedBeforeWriting() {
        assertThrows(IllegalArgumentException::class.java) { MaterialEditor(title = "中".repeat(86)).data() }
        assertThrows(IllegalArgumentException::class.java) { MaterialEditor(kind = "bookmark", title = "书签", url = "https://user:password@example.test/a").data() }
        val data = MaterialEditor(kind = "bookmark", title = "书签", url = "https://example.test/a?b=c", content = "精确原文\r\n").data()
        assertEquals("精确原文\r\n", data.getString("content"))
        assertTrue(data.isNull("file"))
    }
    @Test fun restoringDraftPreservesBaseAndDoesNotCreateAWrite() {
        val old = json("id" to "entry-a", "kind" to "note", "version" to 9007199254740993L, "deleted" to false,
            "data" to json("title" to "旧标题", "collection" to "", "tags" to JSONArray(listOf("带,逗号")), "links" to JSONArray(), "content" to "旧正文", "url" to null, "file" to null))
        val value = MaterialEditor.from(old).copy(content = "本机内容")
        val restored = MaterialEditor.restore(value.stored())
        assertEquals(9007199254740993L, restored.version)
        assertEquals(old.toString(), restored.original)
        assertEquals("带,逗号", restored.data().getJSONArray("tags").getString(0))
        assertEquals("replace", restored.command().getJSONObject("operation").getString("type"))
    }
    @Test fun filtersUseWholeReplicaAndBinaryIdentityOrdering() {
        fun row(id: String, title: String, deleted: Boolean = false) = json("id" to id, "kind" to "note", "version" to 1L, "deleted" to deleted,
            "data" to json("title" to title, "collection" to "阅读", "tags" to JSONArray(listOf("标签")), "links" to JSONArray(), "content" to "Notes", "url" to null, "file" to null))
        val rows = (1..31).map { row("id-${it.toString().padStart(2, '0')}", "条目 $it") } + row("deleted", "条目", true)
        val filtered = filterMaterials(rows.reversed(), "note", "notes", "阅读", "标签")
        assertEquals(31, filtered.size)
        assertEquals("id-01", filtered.first().getString("id"))
        assertEquals("id-31", filtered.last().getString("id"))
    }
}
