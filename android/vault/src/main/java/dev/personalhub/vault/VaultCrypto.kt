package dev.personalhub.vault

import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.nio.ByteBuffer
import java.nio.CharBuffer
import java.nio.charset.CodingErrorAction
import java.nio.charset.StandardCharsets
import java.security.SecureRandom
import java.util.Base64
import java.util.UUID
import javax.crypto.Cipher
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.PBEKeySpec
import javax.crypto.spec.SecretKeySpec

/** Format 1 only. Plaintext and keys are never persistence models. */
object VaultCrypto {
    private val random = SecureRandom()
    private val identifier = Regex("[A-Za-z0-9_-]{1,64}")
    private const val MAX_PLAIN = 65536
    private val fields = setOf("format", "title", "username", "password", "url", "note", "tags", "links")
    private val linkKinds = setOf("todo", "event", "project", "finance", "material", "mail")

    class Key internal constructor(private var bytes: ByteArray?) : AutoCloseable {
        @Synchronized internal fun copy(): ByteArray = bytes?.copyOf() ?: error("密码库已锁定")
        @Synchronized override fun close() { bytes?.fill(0); bytes = null }
    }
    fun id(): String = UUID.randomUUID().toString()
    fun validId(value: String): Boolean = identifier.matches(value)
    private fun exact(value: JSONObject, keys: Set<String>) {
        require(value.keys().asSequence().toSet() == keys) { "密码库数据含缺失或未知字段" }
    }
    private fun fixed(value: JSONObject, key: String, expected: Int) {
        require(value.get(key) is Number && value.get(key).toString() == expected.toString()) { "不支持的密码库格式或参数" }
    }
    private fun identifiers(value: JSONObject) {
        fixed(value, "format", 1)
        require(value.get("vault_id") is String && value.get("key_id") is String)
        require(validId(value.getString("vault_id")) && validId(value.getString("key_id")))
    }
    internal fun encode(bytes: ByteArray): String = Base64.getEncoder().encodeToString(bytes)
    internal fun decode(value: String, minimum: Int, maximum: Int = minimum): ByteArray {
        require(value.length <= ((maximum + 2) / 3) * 4) { "密文长度超限" }
        require(Regex("(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?").matches(value))
        val result = Base64.getDecoder().decode(value)
        require(result.size in minimum..maximum && encode(result) == value) { "Base64 编码无效" }
        return result
    }
    fun validateHeader(value: JSONObject): JSONObject {
        exact(value, setOf("format", "vault_id", "key_id", "kdf", "wrap")); identifiers(value)
        val kdf = value.getJSONObject("kdf"); val wrap = value.getJSONObject("wrap")
        exact(kdf, setOf("name", "hash", "iterations", "salt")); exact(wrap, setOf("iv", "ciphertext"))
        require(kdf.getString("name") == "PBKDF2" && kdf.getString("hash") == "SHA-256")
        fixed(kdf, "iterations", 600000)
        decode(kdf.getString("salt"), 16); decode(wrap.getString("iv"), 12); decode(wrap.getString("ciphertext"), 48)
        return value
    }
    fun validateItem(value: JSONObject): JSONObject {
        exact(value, setOf("format", "vault_id", "key_id", "revision_id", "iv", "ciphertext")); identifiers(value)
        require(value.get("revision_id") is String)
        require(validId(value.getString("revision_id")))
        decode(value.getString("iv"), 12); decode(value.getString("ciphertext"), 17, MAX_PLAIN + 16)
        return value
    }
    fun validatePlain(value: JSONObject, requireTitle: Boolean = false): JSONObject {
        exact(value, fields); fixed(value, "format", 1)
        listOf("title" to 512, "username" to 2048, "password" to 8192, "url" to 2048, "note" to 49152).forEach { (field, maximum) ->
            require(value.get(field) is String && utf8Size(value.getString(field)) <= maximum) { "$field 内容超出 UTF-8 字节限制" }
        }
        if (requireTitle) require(value.getString("title").isNotBlank()) { "请输入标题" }
        val url = value.getString("url")
        if (url.isNotEmpty()) {
            val uri = try { URI(url) } catch (_: Exception) { throw IllegalArgumentException("网址格式无效") }
            require(uri.scheme?.lowercase() in setOf("http", "https") && !uri.rawAuthority.isNullOrBlank() && uri.rawUserInfo == null) { "网址只支持不含用户名和密码的 HTTP/HTTPS 地址" }
        }
        val tags = value.getJSONArray("tags"); require(tags.length() <= 32)
        val seenTags = mutableSetOf<String>()
        for (i in 0 until tags.length()) {
            require(tags.get(i) is String)
            val tag = tags.getString(i)
            require(tag.isNotBlank() && utf8Size(tag) <= 128 && seenTags.add(tag)) { "标签重复、为空或过长" }
        }
        val links = value.getJSONArray("links"); require(links.length() <= 32)
        val seenLinks = mutableSetOf<String>()
        for (i in 0 until links.length()) {
            val link = links.getJSONObject(i); exact(link, setOf("kind", "id"))
            val kind = link.getString("kind"); val id = link.getString("id")
            require(kind in linkKinds && validId(id) && seenLinks.add("$kind:$id")) { "关联类型、ID 或唯一性无效" }
        }
        val encoded = jsonBytes(value)
        try { require(encoded.size <= MAX_PLAIN) { "条目超过 64 KiB" } } finally { encoded.fill(0) }
        return value
    }
    fun empty(): JSONObject = JSONObject().put("format", 1).put("title", "").put("username", "")
        .put("password", "").put("url", "").put("note", "").put("tags", JSONArray()).put("links", JSONArray())

    // TextEncoder counts isolated UTF-16 surrogates as U+FFFD (three UTF-8 bytes).
    private fun utf8Size(value: String): Int {
        var bytes = 0; var i = 0
        while (i < value.length) {
            val c = value[i]
            bytes += when {
                Character.isHighSurrogate(c) && i + 1 < value.length && Character.isLowSurrogate(value[i + 1]) -> { i++; 4 }
                c.code < 0x80 -> 1
                c.code < 0x800 -> 2
                else -> 3
            }
            i++
        }
        return bytes
    }

    /** JSON.stringify semantics: preserve isolated code units as escapes before UTF-8 encoding.
     * Android's JSONObject writer and UTF-8 encoder otherwise silently turn them into '?'. */
    internal fun jsonBytes(value: JSONObject): ByteArray = buildString { appendJson(value) }.toByteArray(Charsets.UTF_8)
    private fun StringBuilder.appendJson(value: Any?) {
        when (value) {
            null, JSONObject.NULL -> append("null")
            is JSONObject -> {
                append('{')
                value.keys().asSequence().forEachIndexed { index, name ->
                    if (index > 0) append(',')
                    appendJsonString(name); append(':'); appendJson(value.get(name))
                }
                append('}')
            }
            is JSONArray -> {
                append('[')
                for (i in 0 until value.length()) { if (i > 0) append(','); appendJson(value.get(i)) }
                append(']')
            }
            is String -> appendJsonString(value)
            is Boolean, is Number -> append(value.toString())
            else -> error("密码库 JSON 类型无效")
        }
    }
    private fun StringBuilder.appendJsonString(value: String) {
        append('"'); var i = 0
        while (i < value.length) {
            val c = value[i]
            when (c) {
                '"' -> append("\\\"")
                '\\' -> append("\\\\")
                '\b' -> append("\\b")
                '\u000C' -> append("\\f")
                '\n' -> append("\\n")
                '\r' -> append("\\r")
                '\t' -> append("\\t")
                else -> when {
                    Character.isHighSurrogate(c) && i + 1 < value.length && Character.isLowSurrogate(value[i + 1]) -> { append(c); append(value[++i]) }
                    c.code < 0x20 || Character.isSurrogate(c) -> { append("\\u"); append(c.code.toString(16).padStart(4, '0')) }
                    else -> append(c)
                }
            }
            i++
        }
        append('"')
    }

    // Match TextEncoder's handling of unpaired UTF-16 surrogates, without Unicode normalization.
    private fun scalarCharacters(input: CharArray): CharArray {
        val result = input.copyOf(); var i = 0
        while (i < result.size) {
            if (Character.isHighSurrogate(result[i])) {
                if (i + 1 < result.size && Character.isLowSurrogate(result[i + 1])) i++ else result[i] = '\uFFFD'
            } else if (Character.isLowSurrogate(result[i])) result[i] = '\uFFFD'
            i++
        }
        return result
    }
    private fun derive(password: CharArray, salt: String): ByteArray {
        val chars = scalarCharacters(password)
        val buffer = StandardCharsets.UTF_8.encode(CharBuffer.wrap(chars)); val size = buffer.remaining()
        if (buffer.hasArray()) buffer.array().fill(0)
        try {
            require(size in 1..1024) { "主密码需为 1–1024 个 UTF-8 字节" }
            val spec = PBEKeySpec(chars, decode(salt, 16), 600000, 256)
            return try { SecretKeyFactory.getInstance("PBKDF2WithHmacSHA256").generateSecret(spec).encoded }
            finally { spec.clearPassword() }
        } finally { chars.fill('\u0000') }
    }
    private fun wrapAad(header: JSONObject): ByteArray =
        ("[\"personal-hub-vault-wrap\",1,\"${header.getString("vault_id")}\",\"${header.getString("key_id")}\",\"PBKDF2\",\"SHA-256\",600000,\"${header.getJSONObject("kdf").getString("salt")}\"]").toByteArray(Charsets.UTF_8)
    private fun itemAad(id: String, data: JSONObject): ByteArray {
        require(validId(id) && id != "vault-header")
        return ("[\"personal-hub-vault-item\",1,\"${data.getString("vault_id")}\",\"${data.getString("key_id")}\",\"$id\",\"${data.getString("revision_id")}\"]").toByteArray(Charsets.UTF_8)
    }
    private fun crypt(mode: Int, key: ByteArray, iv: String, aad: ByteArray, input: ByteArray): ByteArray {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(mode, SecretKeySpec(key, "AES"), GCMParameterSpec(128, decode(iv, 12)))
        cipher.updateAAD(aad); return cipher.doFinal(input)
    }
    private fun randomBytes(count: Int): ByteArray = ByteArray(count).also(random::nextBytes)
    private fun header(vaultId: String, keyId: String): JSONObject = JSONObject().put("format", 1)
        .put("vault_id", vaultId).put("key_id", keyId)
        .put("kdf", JSONObject().put("name", "PBKDF2").put("hash", "SHA-256").put("iterations", 600000).put("salt", encode(randomBytes(16))))
        .put("wrap", JSONObject().put("iv", encode(randomBytes(12))).put("ciphertext", ""))
    private fun wrap(password: CharArray, next: JSONObject, dek: ByteArray): JSONObject {
        val kek = derive(password, next.getJSONObject("kdf").getString("salt"))
        try {
            val wrapped = crypt(Cipher.ENCRYPT_MODE, kek, next.getJSONObject("wrap").getString("iv"), wrapAad(next), dek)
            next.getJSONObject("wrap").put("ciphertext", encode(wrapped)); wrapped.fill(0)
            return validateHeader(next)
        } finally { kek.fill(0) }
    }
    fun initialize(password: CharArray): JSONObject {
        val bytes = randomBytes(32)
        return try { wrap(password, header(id(), id()), bytes) } finally { bytes.fill(0) }
    }
    fun unlock(password: CharArray, header: JSONObject): Key {
        validateHeader(header)
        val kek = derive(password, header.getJSONObject("kdf").getString("salt"))
        try {
            val wrap = header.getJSONObject("wrap")
            val bytes = crypt(Cipher.DECRYPT_MODE, kek, wrap.getString("iv"), wrapAad(header), decode(wrap.getString("ciphertext"), 48))
            require(bytes.size == 32); return Key(bytes)
        } catch (_: Exception) { throw IllegalArgumentException("主密码不正确或密码库数据已损坏") }
        finally { kek.fill(0) }
    }
    fun rewrap(currentPassword: CharArray, nextPassword: CharArray, current: JSONObject): JSONObject {
        val key = unlock(currentPassword, current); val bytes = key.copy()
        return try { wrap(nextPassword, header(current.getString("vault_id"), current.getString("key_id")), bytes) }
        finally { bytes.fill(0); key.close() }
    }
    fun encrypt(key: Key, header: JSONObject, itemId: String, plain: JSONObject): JSONObject {
        validateHeader(header); validatePlain(plain)
        val data = JSONObject().put("format", 1).put("vault_id", header.getString("vault_id"))
            .put("key_id", header.getString("key_id")).put("revision_id", id()).put("iv", encode(randomBytes(12))).put("ciphertext", "")
        val bytes = jsonBytes(plain); val secret = key.copy()
        return try {
            val cipher = crypt(Cipher.ENCRYPT_MODE, secret, data.getString("iv"), itemAad(itemId, data), bytes)
            data.put("ciphertext", encode(cipher)); cipher.fill(0); validateItem(data)
        } finally { bytes.fill(0); secret.fill(0) }
    }
    fun decrypt(key: Key, header: JSONObject, itemId: String, data: JSONObject): JSONObject {
        validateHeader(header); validateItem(data)
        require(data.getString("vault_id") == header.getString("vault_id") && data.getString("key_id") == header.getString("key_id"))
        val secret = key.copy(); var bytes: ByteArray? = null
        try {
            bytes = crypt(Cipher.DECRYPT_MODE, secret, data.getString("iv"), itemAad(itemId, data), decode(data.getString("ciphertext"), 17, MAX_PLAIN + 16))
            require(bytes.size <= MAX_PLAIN)
            val text = StandardCharsets.UTF_8.newDecoder().onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT).decode(ByteBuffer.wrap(bytes)).toString()
            return validatePlain(JSONObject(text))
        } catch (_: Exception) { throw IllegalArgumentException("此条目无法认证解密，请保留密文并核对备份") }
        finally { bytes?.fill(0); secret.fill(0) }
    }
    fun generate(length: Int = 24, alphabet: String = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*+-=?"): String {
        require(length in 12..128 && alphabet.length in 2..128 && alphabet.toSet().size == alphabet.length && alphabet.all { it.code in 0x21..0x7e })
        val cutoff = 256 - (256 % alphabet.length)
        return buildString { while (this.length < length) { val n = random.nextInt(256); if (n < cutoff) append(alphabet[n % alphabet.length]) } }
    }
}
