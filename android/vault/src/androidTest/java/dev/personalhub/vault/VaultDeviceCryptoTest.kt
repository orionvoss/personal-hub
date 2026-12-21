package dev.personalhub.vault

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

/** Uses only committed synthetic fixtures, never any installed user's vault. */
@RunWith(AndroidJUnit4::class)
class VaultDeviceCryptoTest {
    @Test fun webAndAndroidProvidersInteroperate() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val fixture = instrumentation.context.assets.open("web-vault-vector.json").bufferedReader().use { JSONObject(it.readText()) }
        val webHeader = fixture.getJSONObject("header")
        val key = VaultCrypto.unlock(fixture.getString("password").toCharArray(), webHeader)
        val plain = VaultCrypto.decrypt(key, webHeader, fixture.getString("id"), fixture.getJSONObject("cipher"))
        assertEquals(fixture.getJSONObject("plain").getString("password"), plain.getString("password"))
        val edited = JSONObject(plain.toString()).put("note", "Android 设备修改的模拟备注 \uD800 / \uDC00 🔐")
        val editedCipher = VaultCrypto.encrypt(key, webHeader, fixture.getString("id"), edited)
        val password = "phubk2_" + "01".repeat(32)
        val next = "phubk2_" + "02".repeat(32)
        val header = VaultCrypto.initialize(password.toCharArray())
        val androidKey = VaultCrypto.unlock(password.toCharArray(), header)
        val cipher = VaultCrypto.encrypt(androidKey, header, "fixture-android-entry", plain)
        val changed = VaultCrypto.rewrap(password.toCharArray(), next.toCharArray(), header)
        val changedKey = VaultCrypto.unlock(next.toCharArray(), changed)
        assertEquals(plain.getString("note"), VaultCrypto.decrypt(changedKey, changed, "fixture-android-entry", cipher).getString("note"))
        try { VaultCrypto.decrypt(key, webHeader, "wrong-id", fixture.getJSONObject("cipher")); fail("Wrong AAD was accepted") } catch (_: IllegalArgumentException) { }
        try { VaultCrypto.unlock(password.toCharArray(), changed); fail("Old password was accepted") } catch (_: IllegalArgumentException) { }
        val output = JSONObject().put("password", password).put("next_password", next).put("header", header).put("changed_header", changed)
            .put("id", "fixture-android-entry").put("cipher", cipher).put("plain", plain).put("web_password", fixture.getString("password"))
            .put("web_header", webHeader).put("web_id", fixture.getString("id")).put("android_edit", editedCipher).put("edited_plain", edited)
        File(instrumentation.targetContext.getExternalFilesDir(null), "vault-device-interop.json").writeBytes(VaultCrypto.jsonBytes(output))
        key.close(); androidKey.close(); changedKey.close()
    }
}
