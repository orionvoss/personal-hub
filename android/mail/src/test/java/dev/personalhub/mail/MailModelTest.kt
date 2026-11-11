package dev.personalhub.mail

import dev.personalhub.shared.json
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class MailModelTest {
    private val account = json("id" to "account-a", "data" to json("address" to "SELF@example.test"))
    private fun message(id: String, from: String, received: String?, sent: String?) = json("id" to id, "kind" to "message", "version" to 1L, "deleted" to false,
        "data" to json("account_id" to "account-a", "from" to json("name" to "", "address" to from), "received_at" to received, "sent_at" to sent))
    @Test fun latestOrderingUsesOffsetNanosecondsAndOutgoingRuleAcrossAllRows() {
        val rows = listOf(
            message("missing", "other@example.test", null, null),
            message("old", "other@example.test", "2026-11-11T10:00:00.000000001+08:00", null),
            message("z-tie", "other@example.test", "2026-11-11T02:00:00.000000002Z", null),
            message("a-tie", "other@example.test", "2026-11-11T10:00:00.000000002+08:00", null),
            message("outgoing", "self@EXAMPLE.test", "2026-11-01T00:00:00Z", "2026-11-12T00:00:00Z"))
        assertEquals(listOf("outgoing", "a-tie", "z-tie", "old", "missing"), orderMessages(rows, listOf(account)).map { it.getString("id") })
        assertEquals("已发", messageTime(rows.last().getJSONObject("data"), account).label)
        assertEquals("收件", messageTime(message("fallback", "self@example.test", "2026-11-11T00:00:00Z", null).getJSONObject("data"), account).label)
    }
    @Test fun leapSecondAndNanoKeysDoNotRoundTripThroughMillis() {
        assertTrue(exactInstant("2016-12-31T23:59:60.100000001Z") > exactInstant("2016-12-31T23:59:59.999999999Z"))
        assertTrue(exactInstant("2016-12-31T23:59:60.100000001Z") < exactInstant("2017-01-01T00:00:00Z"))
        assertEquals(exactInstant("2026-11-11T00:00:00.000000001Z"), exactInstant("2026-11-11T08:00:00.000000001+08:00"))
    }
    @Test fun longerSourceFractionsUseNanoSortKeyWithoutRewritingSource() {
        val source = "2026-11-11T02:00:00.123456789987Z"
        assertEquals(exactInstant("2026-11-11T02:00:00.123456789Z"), exactInstant(source))
        val row = message("long-precision", "other@example.test", source, null)
        val ordered = orderMessages(listOf(row), listOf(account))
        assertEquals(source, ordered.single().getJSONObject("data").getString("received_at"))
    }
    @Test fun unchangedStructuredRecipientsAndTagsSurviveEditingBody() {
        val original = MailEditor(account = "account-a", to = "A, B <a@example.test>", subject = "主题", tags = "标签,含逗号").data()
        val snapshot = json("id" to "draft-a", "version" to 9007199254740993L, "kind" to "draft", "deleted" to false, "data" to original)
        val edited = MailEditor.from(snapshot).copy(body = "新正文")
        val restored = MailEditor.restore(edited.stored())
        assertEquals(original.getJSONArray("to").toString(), restored.data().getJSONArray("to").toString())
        assertEquals("A, B", restored.data().getJSONArray("to").getJSONObject(0).getString("name"))
        assertEquals("标签,含逗号", restored.data().getJSONArray("tags").getString(0))
        assertEquals(9007199254740993L, restored.version)
    }
    @Test fun stagedAttachmentsAndInvalidRecipientsCannotBecomeServerDraft() {
        val file = json("hash" to "a".repeat(64), "bytes" to 10L, "name" to "文件", "content_type" to "text/plain", "local_file" to "pending")
        assertThrows(IllegalArgumentException::class.java) { MailEditor(account = "account-a", attachments = JSONArray(listOf(file)).toString()).data() }
        assertThrows(IllegalArgumentException::class.java) { MailEditor(account = "account-a", to = "not-an-address").data() }
        val empty = MailEditor(account = "account-a").data()
        assertEquals(0, empty.getJSONArray("to").length()) // Saving an empty draft is legal; sending separately requires recipients.
    }
    @Test fun replyAllHonorsReplyToAndExcludesOwnAddressWithoutSplittingNames() {
        val d = json("account_id" to "account-a", "subject" to "主题", "reply_to" to JSONArray(listOf(json("name" to "Reply, Team", "address" to "reply@example.test"))),
            "from" to json("name" to "From", "address" to "from@example.test"), "to" to JSONArray(listOf(json("name" to "Me", "address" to "SELF@example.test"), json("name" to "One", "address" to "one@example.test"))),
            "cc" to JSONArray(listOf(json("name" to "One again", "address" to "ONE@example.test"))), "attachments" to JSONArray())
        val result = MailEditor.reply(json("id" to "message-a", "data" to d), "reply_all", "原正文", "self@example.test").data()
        assertEquals("reply@example.test", result.getJSONArray("to").getJSONObject(0).getString("address"))
        assertEquals(1, result.getJSONArray("cc").length())
        assertEquals("one@example.test", result.getJSONArray("cc").getJSONObject(0).getString("address"))
        assertEquals("message-a", result.getString("source_message_id"))
    }
    @Test fun replyingToAnOwnSentMessageKeepsOriginalRecipientsInsteadOfMailingSelf() {
        val d = json("account_id" to "account-a", "subject" to "已发", "reply_to" to JSONArray(),
            "from" to json("name" to "Me", "address" to "SELF@example.test"),
            "to" to JSONArray(listOf(json("name" to "Recipient", "address" to "recipient@example.test"))),
            "cc" to JSONArray(listOf(json("name" to "Copy", "address" to "copy@example.test"), json("name" to "Me", "address" to "self@example.test"))), "attachments" to JSONArray())
        val result = MailEditor.reply(json("id" to "sent", "data" to d), "reply_all", "原正文", "self@example.test").data()
        assertEquals("recipient@example.test", result.getJSONArray("to").getJSONObject(0).getString("address"))
        assertEquals(1, result.getJSONArray("cc").length())
        assertEquals("copy@example.test", result.getJSONArray("cc").getJSONObject(0).getString("address"))
    }
}
