package dev.personalhub.shared

import org.json.JSONArray
import org.junit.Assert.*
import org.junit.Test

class MailReceiptTest {
    private fun account() = json("id" to "mail-account", "kind" to "account", "version" to 2L, "deleted" to false,
        "data" to json("provider" to "hosted", "config_id" to "hosted", "label" to "邮箱", "enabled" to true,
            "remote_id" to "owner@example.test", "address" to "owner@example.test", "status" to "ready", "error" to null, "last_sync_at" to null))
    @Test fun provisionReceiptNeedsCompleteIdentityBeforeFrozenRequestMayBeReleased() {
        val request = FrozenRequest("journal", "install", "generation", "/mail/accounts/mail-account/hosted/provision", "POST",
            json("request_id" to "request", "base_version" to 1L, "address" to "owner@example.test").toString())
        val complete = json("mail" to account(), "sequence" to 4L)
        assertTrue(ReceiptRules.valid(request, complete))
        listOf("provider", "config_id", "label", "enabled", "remote_id", "address", "status", "error", "last_sync_at").forEach { missing ->
            val truncated = json("mail" to account(), "sequence" to 4L)
            truncated.getJSONObject("mail").getJSONObject("data").remove(missing)
            assertFalse("Missing $missing must keep the original request pending", ReceiptRules.valid(request, truncated))
        }
        assertFalse(ReceiptRules.valid(request, json("mail" to account().put("data", json()), "sequence" to 4L)))
    }
    @Test fun missingDraftBodyOrAttachmentsCannotCompleteAWriteReceipt() {
        val data = json("account_id" to "mail-account", "mode" to "new", "source_message_id" to null,
            "to" to JSONArray(), "cc" to JSONArray(), "bcc" to JSONArray(), "subject" to "草稿", "body_text" to "待保留正文",
            "attachments" to JSONArray(), "tags" to JSONArray(), "links" to JSONArray())
        val snapshot = json("id" to "draft", "kind" to "draft", "version" to 1L, "deleted" to false, "data" to data)
        val request = FrozenRequest("journal", "install", "generation", "/mail/drafts", "POST",
            json("request_id" to "request", "id" to "draft", "base_version" to 0L, "data" to data).toString())
        assertTrue(ReceiptRules.valid(request, json("mail" to snapshot, "sequence" to 1L)))
        data.remove("body_text")
        assertFalse(ReceiptRules.valid(request, json("mail" to snapshot, "sequence" to 1L)))
        data.put("body_text", "待保留正文").remove("attachments")
        assertFalse(ReceiptRules.valid(request, json("mail" to snapshot, "sequence" to 1L)))
    }
}
