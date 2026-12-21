package dev.personalhub.mail

import android.graphics.Bitmap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import java.io.File
import java.net.URI

/** All accounts must come from the explicit disposable loopback fixture, never user mail. */
class MailThreeProvidersUiTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val repo get() = (compose.activity.application as Application).repository
    private val system by lazy { NativeSystemUi() }
    private fun shown(text: String) = compose.onAllNodesWithText(text).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
    private fun click(text: String) = compose.onNodeWithText(text).performScrollTo().performClick()
    private fun snapshots() = runBlocking { repo.snapshots("mail") }
    private fun screenshot(name: String) {
        compose.waitForIdle()
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val directory = File(context.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val bitmap = checkNotNull(InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot())
        try { File(directory, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) } } finally { bitmap.recycle() }
    }
    private fun login() {
        val args = InstrumentationRegistry.getArguments()
        val origin = requireNotNull(args.getString("hubOrigin"))
        require(URI(origin).host in setOf("127.0.0.1", "localhost", "::1"))
        val key = requireNotNull(args.getString("hubAccessKey"))
        if (args.getString("hubLogin") == "true") runBlocking { repo.login(origin, key) }
        compose.waitUntil(60000) { repo.state.value.connected || shown("服务器地址") }
        if (!repo.state.value.connected) {
            compose.onNodeWithText("服务器地址").performTextReplacement(origin)
            compose.onNodeWithText("站点访问密钥").performTextReplacement(key)
            click("登录并同步")
        }
        compose.waitUntil(60000) { repo.state.value.baselineReady && !repo.state.value.syncing }
        compose.waitUntil(30000) { compose.onAllNodes(hasText("查找 / 刷新") and isEnabled()).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
    }
    private fun open(account: JSONObject, message: JSONObject) {
        compose.onNodeWithText("邮箱：", substring = true).performScrollTo().performClick()
        compose.onNode(hasText(account.getJSONObject("data").getString("label")) and hasAnyAncestor(isPopup())).performClick()
        compose.onNodeWithText("查找主题、地址、正文或标签").performTextReplacement(message.getJSONObject("data").getString("subject"))
        click("查找 / 刷新")
        compose.waitUntil(30000) { compose.onAllNodesWithTag("mail-message-${message.getString("id")}").fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
        compose.onNodeWithTag("mail-message-${message.getString("id")}").performScrollTo().performClick()
        compose.waitUntil(30000) { shown("下载 / 导出") }
    }
    private fun latestOperation(draftId: String, type: String) = snapshots().filter { row ->
        row.getString("kind") == "operation" && row.getJSONObject("data").getJSONObject("action").let { it.getString("type") == type && it.optString("draft_id") == draftId }
    }.maxByOrNull { it.getLong("version") }
    private fun awaitOperation(draftId: String, type: String): JSONObject {
        var result: JSONObject? = null
        compose.waitUntil(45000) {
            runBlocking { repo.synchronize() }
            result = latestOperation(draftId, type)
            result?.getJSONObject("data")?.getString("state") in setOf("accepted", "confirmed", "unknown", "failed", "conflict")
        }
        return requireNotNull(result)
    }
    private fun closure(provider: String, accountId: String) {
        login()
        val account = snapshots().single { it.getString("kind") == "account" && it.getString("id") == accountId }
        val source = account.getJSONObject("data")
        assertEquals(provider, source.getString("provider"))
        assertTrue("Fixture mailbox only", source.getString("address").substringAfter('@').let { it.endsWith(".test") || it.endsWith(".localhost") || it == "localhost" })
        val message = snapshots().first { it.getString("kind") == "message" && !it.getBoolean("deleted") && it.getJSONObject("data").let { d ->
            d.getString("account_id") == accountId && !d.getBoolean("remote_missing") && !d.getBoolean("is_draft") && d.getJSONArray("attachments").objects().any { f -> f.getBoolean("complete") && !f.isNull("blob") }
        } }
        open(account, message)
        val attachment = message.getJSONObject("data").getJSONArray("attachments").objects().first { it.getBoolean("complete") && !it.isNull("blob") }
        val exportName = "hub-$provider-${System.nanoTime()}.bin"
        compose.onAllNodesWithText("下载 / 导出")[0].performScrollTo().performClick()
        system.saveDocument(exportName)
        compose.waitUntil(20000) { shown("文件已导出。") }
        assertEquals(attachment.getString("blob"), system.shell("sha256sum /sdcard/Download/$exportName").trim().substringBefore(' '))
        compose.onAllNodesWithText("分享")[0].performScrollTo().performClick()
        check(system.waitPackage("com.android.intentresolver", "android", timeout = 5000))
        screenshot("mail-$provider-attachment-share")
        system.back(); compose.waitUntil(10000) { shown("邮件详情") }

        click("回复全部")
        compose.waitUntil(10000) { shown("邮件正文") }
        val reply = compose.runOnIdle { androidx.lifecycle.ViewModelProvider(compose.activity)[MailViewModel::class.java].editor!! }
        assertEquals("reply_all", reply.mode); assertEquals(message.getString("id"), reply.source)
        val replySubject = "Android $provider 回复草稿 ${System.nanoTime()}"
        compose.onNodeWithText("主题").performTextReplacement(replySubject)
        compose.activityRule.scenario.recreate()
        compose.waitUntil(10000) { shown(replySubject) }
        click("保存 Hub 草稿")
        compose.waitUntil(20000) { shown("编辑草稿") }
        val replyId = snapshots().single { it.getString("kind") == "draft" && it.getJSONObject("data").optString("subject") == replySubject }.getString("id")
        assertNull(latestOperation(replyId, "send"))

        click("收件"); open(account, message)
        click("转发")
        compose.waitUntil(10000) { shown("邮件正文") }
        val recipient = if (provider == "hosted") source.getString("address") else "recipient@example.test"
        compose.onNodeWithText("收件人（每行一个）").performTextReplacement(recipient)
        click("抄送与密送")
        compose.onNodeWithText("抄送（每行一个）").performTextReplacement(if (provider == "hosted") recipient else "cc@example.test")
        compose.onNodeWithText("密送（每行一个）").performTextReplacement(if (provider == "hosted") recipient else "bcc@example.test")
        val subject = "Android $provider 转发发送 ${System.nanoTime()}"
        compose.onNodeWithText("主题").performTextReplacement(subject)
        val body = "只在隔离环境发送的合成邮件。\n原附件完整转发。"
        compose.onNodeWithText("邮件正文").performTextReplacement(body)
        compose.onNodeWithText(body).assertExists()
        val staged = compose.runOnIdle { androidx.lifecycle.ViewModelProvider(compose.activity)[MailViewModel::class.java].editor!! }
        val draftId = staged.id
        assertEquals("forward", staged.mode)
        assertTrue(org.json.JSONArray(staged.attachments).length() > 0)
        screenshot("mail-$provider-forward-editor")
        if (provider != "hosted") {
            click("保存原邮箱草稿"); compose.onNodeWithText("确认").performClick()
            val operation = awaitOperation(draftId, "save_draft")
            assertEquals("confirmed", operation.getJSONObject("data").getString("state"))
            assertNull(latestOperation(draftId, "send"))
            click("草稿")
            compose.onNode(hasText("编辑草稿") and hasAnyAncestor(hasTestTag("mail-draft-$draftId"))).performScrollTo().performClick()
        }
        click("发送邮件"); compose.onNodeWithText("明确发送这封邮件？").assertExists(); compose.onNodeWithText("确认").performClick()
        val operation = awaitOperation(draftId, "send")
        val data = operation.getJSONObject("data")
        assertTrue(data.getString("state") in setOf("accepted", "confirmed"))
        val frozen = data.getJSONObject("frozen_draft")
        assertEquals(subject, frozen.getString("subject")); assertEquals(body, frozen.getString("body_text"))
        assertEquals(recipient, frozen.getJSONArray("to").getJSONObject(0).getString("address"))
        assertEquals(1, frozen.getJSONArray("cc").length()); assertEquals(1, frozen.getJSONArray("bcc").length())
        assertEquals(attachment.getString("blob"), frozen.getJSONArray("attachments").getJSONObject(0).getString("hash"))
        compose.waitUntil(20000) { shown("刷新操作结果") }; click("刷新操作结果")
        compose.onNodeWithTag("mail-operation-${operation.getString("id")}").performScrollTo()
        screenshot("mail-$provider-explicit-send")
        if (provider == "hosted") {
            click("邮箱")
            compose.onNode(hasText("同步原邮箱") and hasAnyAncestor(hasTestTag("mail-account-$accountId"))).performScrollTo().performClick()
            compose.onNodeWithText("确认").performClick()
            compose.waitUntil(45000) {
                runBlocking { repo.synchronize() }
                val current = snapshots()
                current.any { it.getString("kind") == "message" && !it.getBoolean("deleted") && it.getJSONObject("data").let { d -> d.getString("account_id") == accountId && d.getString("subject") == subject } } &&
                    current.single { it.getString("id") == operation.getString("id") }.getJSONObject("data").let {
                        it.getString("state") == "confirmed" && it.getString("phase") == "smtp_delivered"
                    }
            }
            val delivered = snapshots().single { it.getString("id") == operation.getString("id") }.getJSONObject("data")
            assertEquals("confirmed", delivered.getString("state"))
            assertEquals("smtp_delivered", delivered.getString("phase"))
            assertEquals(frozen.toString(), delivered.getJSONObject("frozen_draft").toString())
            click("刷新操作结果")
            compose.onNodeWithTag("mail-operation-${operation.getString("id")}").performScrollTo()
            screenshot("mail-hosted-next-hop-confirmed")
        }
        val count = snapshots().count { it.getString("kind") == "operation" && it.getJSONObject("data").getJSONObject("action").optString("draft_id") == draftId }
        compose.activityRule.scenario.recreate()
        runBlocking { repo.synchronize() }
        assertEquals(count, snapshots().count { it.getString("kind") == "operation" && it.getJSONObject("data").getJSONObject("action").optString("draft_id") == draftId })
    }
    @Test fun graphDailyWorkflow() = closure("graph", "preview-outlook")
    @Test fun gmailDailyWorkflow() = closure("gmail", "preview-gmail")
    @Test fun hostedDailyWorkflow() = closure("hosted", InstrumentationRegistry.getArguments().getString("hubMailAccountId") ?: "preview-hosted")
}
