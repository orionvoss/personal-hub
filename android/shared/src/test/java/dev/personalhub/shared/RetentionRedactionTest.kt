package dev.personalhub.shared

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class RetentionRedactionTest {
    private fun visible(value: Any?): List<String> = when (value) {
        is JSONObject, is JSONArray -> retentionChildren(value).flatMap { (key, child) -> listOf(key) + visible(child) }
        else -> listOf(value.toString())
    }
    @Test fun credentialsAreOmittedAtEveryDepthButRecoveryEvidenceRemainsVisible() {
        val record = json(
            "credentials" to "never-show-encrypted-installation",
            "enrollment" to "never-show-enrollment",
            "cursor" to "123",
            "snapshots" to JSONArray().put(json("id" to "retained-object", "data" to json("clientSecret" to "never-show-client-secret", "title" to "retained title"))),
            "request" to json("request_id" to "original-request", "client" to json("id" to "installation-id", "secret" to "never-show-proof"),
                "operation" to json("type" to "put", "data" to json("ciphertext" to "preserved-ciphertext", "revision_id" to "original-revision"))),
        )
        val output = visible(record)
        assertFalse(output.any { it.startsWith("never-show") })
        assertTrue(output.containsAll(listOf("123", "retained-object", "retained title", "original-request", "installation-id", "preserved-ciphertext", "original-revision")))
        assertEquals("never-show-proof", record.getJSONObject("request").getJSONObject("client").getString("secret"))
        assertEquals("never-show-encrypted-installation", record.getString("credentials"))
    }
}
