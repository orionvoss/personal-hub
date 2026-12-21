package dev.personalhub.vault

import java.io.File
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class VaultCryptoTest {
    private fun fixture(): JSONObject = javaClass.classLoader!!.getResourceAsStream("web-vault-vector.json")!!.bufferedReader().use { JSONObject(it.readText()) }
    private fun reject(block: () -> Unit) {
        try { block(); fail("Expected authenticated validation failure") } catch (expected: Exception) { }
    }
    @Test fun webUtf8EnvelopeAndAndroidRoundTrip() {
        val web = fixture()
        val webHeader = web.getJSONObject("header")
        val key = VaultCrypto.unlock(web.getString("password").toCharArray(), webHeader)
        val plain = VaultCrypto.decrypt(key, webHeader, web.getString("id"), web.getJSONObject("cipher"))
        assertEquals(web.getJSONObject("plain").getString("note"), plain.getString("note"))
        assertEquals(web.getJSONObject("plain").getString("password"), plain.getString("password"))
        reject { VaultCrypto.unlock(("phubk2_" + "03".repeat(32)).toCharArray(), webHeader) }
        val edited = JSONObject(plain.toString()).put("note", "Android 修改的模拟备注 \uD800 / \uDC00 🔐")
        val editedCipher = VaultCrypto.encrypt(key, webHeader, web.getString("id"), edited)
        val password = "phubk2_" + "01".repeat(32)
        val nextPassword = "phubk2_" + "02".repeat(32)
        val header = VaultCrypto.initialize(password.toCharArray())
        val androidKey = VaultCrypto.unlock(password.toCharArray(), header)
        val id = "fixture-android-entry"
        val cipher = VaultCrypto.encrypt(androidKey, header, id, plain)
        val rewrapped = VaultCrypto.rewrap(password.toCharArray(), nextPassword.toCharArray(), header)
        val changedKey = VaultCrypto.unlock(nextPassword.toCharArray(), rewrapped)
        assertEquals(plain.getString("password"), VaultCrypto.decrypt(changedKey, rewrapped, id, cipher).getString("password"))
        assertEquals(header.getString("key_id"), rewrapped.getString("key_id"))
        assertNotEquals(header.getJSONObject("kdf").getString("salt"), rewrapped.getJSONObject("kdf").getString("salt"))
        reject { VaultCrypto.unlock(password.toCharArray(), rewrapped) }
        val output = JSONObject().put("password", password).put("next_password", nextPassword).put("header", header)
            .put("changed_header", rewrapped).put("id", id).put("cipher", cipher).put("plain", plain)
            .put("web_password", web.getString("password")).put("web_header", webHeader).put("web_id", web.getString("id"))
            .put("android_edit", editedCipher).put("edited_plain", edited)
        val destination = File("build/vault-interop/android-vault-vector.json")
        destination.parentFile!!.mkdirs(); destination.writeBytes(VaultCrypto.jsonBytes(output))
        key.close(); androidKey.close(); changedKey.close()
    }
    @Test fun rejectsWrongKeysTamperingAndCrossObjectMoves() {
        val web = fixture(); val header = web.getJSONObject("header")
        val key = VaultCrypto.unlock(web.getString("password").toCharArray(), header)
        val id = web.getString("id"); val cipher = web.getJSONObject("cipher")
        reject { VaultCrypto.unlock("wrong password".toCharArray(), header) }
        reject { VaultCrypto.decrypt(key, header, "other-item", cipher) }
        reject { VaultCrypto.decrypt(key, header, id, JSONObject(cipher.toString()).put("revision_id", "other-revision")) }
        for (field in listOf("iv", "ciphertext")) {
            val changed = JSONObject(cipher.toString())
            val bytes = VaultCrypto.decode(changed.getString(field), if (field == "iv") 12 else 17, if (field == "iv") 12 else 65552)
            bytes[bytes.lastIndex] = (bytes.last().toInt() xor 1).toByte()
            changed.put(field, VaultCrypto.encode(bytes))
            reject { VaultCrypto.decrypt(key, header, id, changed) }
        }
        key.close(); reject { VaultCrypto.decrypt(key, header, id, cipher) }
    }
    @Test fun rejectsUnsupportedParametersAndInvalidPlaintext() {
        val web = fixture(); val header = web.getJSONObject("header")
        val changed = JSONObject(header.toString()); changed.getJSONObject("kdf").put("iterations", 1)
        reject { VaultCrypto.validateHeader(changed) }
        reject { VaultCrypto.decode("AB==", 1) }
        reject { VaultCrypto.validatePlain(JSONObject(web.getJSONObject("plain").toString()).put("url", "javascript:alert(1)")) }
        reject { VaultCrypto.validatePlain(JSONObject(web.getJSONObject("plain").toString()).put("url", "https://user:password@example.invalid")) }
        reject { VaultCrypto.validatePlain(JSONObject(web.getJSONObject("plain").toString()).put("note", "中".repeat(18000))) }
        reject { VaultCrypto.validatePlain(JSONObject(web.getJSONObject("plain").toString()).put("extra", true)) }
        assertEquals(24, VaultCrypto.generate().length)
        assertTrue(VaultCrypto.generate(128, "ab").all { it in "ab" })
        reject { VaultCrypto.generate(11) }; reject { VaultCrypto.generate(129) }
    }
    @Test fun preservesUnpairedCodeUnitsAndWebUtf8Limits() {
        val note = "\uD800 / \uDC00 🔐 \u2028 \u0000\b\u000C\n\r\t \" \\"
        val plain = VaultCrypto.empty().put("note", note)
        val serialized = VaultCrypto.jsonBytes(plain).toString(Charsets.UTF_8)
        assertEquals(note, JSONObject(serialized).getString("note"))
        assertTrue(serialized.contains("\\ud800 / \\udc00"))
        assertFalse(serialized.contains("\\/"))
        VaultCrypto.validatePlain(VaultCrypto.empty().put("title", "\uD800".repeat(170)))
        reject { VaultCrypto.validatePlain(VaultCrypto.empty().put("title", "\uD800".repeat(171))) }
        reject { VaultCrypto.validatePlain(VaultCrypto.empty().put("tags", org.json.JSONArray().put("\uDC00".repeat(43)))) }
    }
}
