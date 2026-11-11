package dev.personalhub.mail

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import dev.personalhub.shared.HubRepository
import dev.personalhub.shared.json
import dev.personalhub.shared.newId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

internal class MailFiles(private val app: Context, private val repo: HubRepository) {
    private fun hash(bytes: ByteArray) = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
    suspend fun stage(uri: Uri): JSONObject = withContext(Dispatchers.IO) {
        val resolver = app.contentResolver
        var name = "附件"
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) name = it.getString(0) }
        require(name.isNotEmpty() && validLine(name, 255)) { "附件名称最多 255 字节，不能包含控制字符。" }
        val directory = File(app.filesDir, "mail-staging").apply { mkdirs() }
        val target = File(directory, newId())
        try {
            resolver.openInputStream(uri)!!.use { input -> target.outputStream().use { output ->
                val buffer = ByteArray(32768); var size = 0
                while (true) { val n = input.read(buffer); if (n < 0) break; size += n; require(size <= 2097152) { "单个发件附件最多 2 MiB。" }; output.write(buffer, 0, n) }
            } }
            val bytes = target.readBytes()
            json("hash" to hash(bytes), "bytes" to bytes.size.toLong(), "name" to name, "content_type" to (resolver.getType(uri) ?: "application/octet-stream"), "local_file" to target.name)
        } catch (e: Exception) { target.delete(); throw e }
    }
    suspend fun discardStaged(names: List<String>) = withContext(Dispatchers.IO) {
        names.filter(::validId).forEach { File(app.filesDir, "mail-staging/$it").delete() }
    }
    suspend fun upload(value: JSONObject, expectedContext: String): JSONObject {
        val name = value.getString("local_file"); require(validId(name))
        val bytes = withContext(Dispatchers.IO) { File(app.filesDir, "mail-staging/$name").readBytes() }
        require(bytes.size.toLong() == value.getLong("bytes") && hash(bytes) == value.getString("hash")) { "本机附件校验失败。" }
        val receipt = repo.upload("/mail/blobs", bytes, expectedContext = expectedContext)
        require(receipt.getLong("bytes") == value.getLong("bytes") && receipt.getString("hash") == value.getString("hash")) { "附件上传回执校验失败。" }
        return JSONObject(value.toString()).apply { remove("local_file") }
    }
    suspend fun download(digest: String, bytes: Long, name: String): File = withContext(Dispatchers.IO) {
        require(Regex("[0-9a-f]{64}").matches(digest))
        val directory = File(app.cacheDir, "shared/$digest").apply { mkdirs() }
        val cleaned = name.replace(Regex("[\\\\/\\p{Cntrl}]"), "_")
        val safe = StringBuilder()
        for (point in cleaned.codePoints().toArray()) {
            val part = String(Character.toChars(point))
            if ((safe.toString() + part).toByteArray(Charsets.UTF_8).size > 240) break
            safe.append(part)
        }
        val safeName = safe.toString().takeUnless { it.isBlank() || it == "." || it == ".." } ?: "附件"
        val target = File(directory, safeName)
        fun valid(content: ByteArray) = content.size.toLong() == bytes && hash(content) == digest
        if (!target.exists() || !valid(target.readBytes())) {
            val content = repo.download("/mail/blobs/$digest")
            require(valid(content)) { "下载文件长度或 SHA-256 不符。" }; target.writeBytes(content)
        }
        target
    }
    suspend fun export(file: File, uri: Uri) = withContext(Dispatchers.IO) { app.contentResolver.openOutputStream(uri, "wt")!!.use { output -> file.inputStream().use { it.copyTo(output) } } }
    suspend fun textFile(text: String, name: String): File = withContext(Dispatchers.IO) {
        val directory = File(app.cacheDir, "shared").apply { mkdirs() }
        File(directory, newId() + "-" + name).apply { writeText(text, Charsets.UTF_8) }
    }
}
