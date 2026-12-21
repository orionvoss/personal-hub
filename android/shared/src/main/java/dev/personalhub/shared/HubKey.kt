package dev.personalhub.shared

import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/** HKDF-SHA256, same ASCII input and single expansion block as web/shared/hub-key.js. */
object HubKey {
    private fun derive(root: CharArray, purpose: String): ByteArray {
        require(root.size == 71 && "phubk2_".indices.all { root[it] == "phubk2_"[it] } &&
            (7 until root.size).all { root[it] in "0123456789abcdef" }) { "请输入完整的 Hub 访问密钥" }
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(ByteArray(32), mac.algorithm))
        val input = ByteArray(root.size) { root[it].code.toByte() }
        val prk = try { mac.doFinal(input) } finally { input.fill(0) }
        try {
            mac.init(SecretKeySpec(prk, mac.algorithm))
            mac.update("personal-hub/$purpose/v1".toByteArray(Charsets.US_ASCII))
            mac.update(1.toByte())
            return mac.doFinal()
        } finally { prk.fill(0) }
    }

    fun auth(root: String): String {
        val chars = root.toCharArray()
        val bytes = try { derive(chars, "auth") } finally { chars.fill(0.toChar()) }
        return try { bytes.joinToString("", prefix = "phuba1_") { "%02x".format(it) } }
        finally { bytes.fill(0) }
    }

    fun vault(root: CharArray) = derive(root, "vault")
}
