package dev.personalhub.mail

import android.graphics.Bitmap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import java.io.File

/** No real mailbox: the fixture contains only the repository's mock Graph provider. */
class MailUiTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val repo get() = (compose.activity.application as Application).repository
    private fun shown(text: String) = compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
    private fun click(text: String) { compose.onNodeWithText(text).performScrollTo().performClick() }
    private fun login() {
        val args = InstrumentationRegistry.getArguments()
        val origin = requireNotNull(args.getString("hubOrigin")) { "Isolated hubOrigin required" }
        require(java.net.URI(origin).host in setOf("127.0.0.1", "localhost", "::1", "10.0.2.2")) { "UI acceptance must target the isolated loopback fixture" }
        val key = requireNotNull(args.getString("hubAccessKey")) { "Isolated hubAccessKey required" }
        compose.waitUntil(60000) { repo.state.value.connected || shown("服务器地址") }
        if (!repo.state.value.connected) {
            compose.onNodeWithText("服务器地址").performTextReplacement(origin)
            compose.onNodeWithText("站点访问密钥").performTextReplacement(key)
            click("登录并同步")
        }
        compose.waitUntil(60000) { repo.state.value.baselineReady && !repo.state.value.syncing }
        compose.waitUntil(30000) { shown("查找 / 刷新") }
    }
    private fun screenshot(name: String) {
        compose.waitForIdle()
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val directory = File(instrumentation.targetContext.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val bitmap = checkNotNull(instrumentation.uiAutomation.takeScreenshot())
        try { File(directory, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) } } finally { bitmap.recycle() }
    }
    @Test fun fullPaginationDraftAndExplicitMockSendThroughNativeUi() {
        login()
        compose.onNodeWithText("邮箱：", substring = true).performScrollTo().performClick()
        compose.onNode(hasText("全部邮箱") and hasAnyAncestor(isPopup())).performClick()
        click("查找 / 刷新")
        compose.waitUntil(30000) { shown("更多邮件") }
        screenshot("mail-latest-list")
        repeat(20) {
            if (shown("更多邮件")) {
                click("更多邮件")
                compose.waitUntil(30000) { compose.onAllNodes(hasText("查找 / 刷新") and isEnabled()).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
            }
        }
        assertFalse("The entire fixture list must be exhausted", shown("更多邮件"))
        compose.onNodeWithText("日常邮件排序样本 24（模拟）", substring = true).assertExists()
        click("写邮件")
        val fixtureAccount = runBlocking { repo.snapshots("mail") }.single { it.getString("id") == "preview-outlook" }
        assertEquals("outlook@example.test", fixtureAccount.getJSONObject("data").getString("address"))
        compose.onNodeWithText("来源邮箱：", substring = true).performScrollTo().performClick()
        compose.onNodeWithText("工作邮箱（模拟）").performClick()
        compose.onNodeWithText("来源邮箱：工作邮箱（模拟）").assertExists()
        val subject = "Android UI 明确发送验收 ${System.nanoTime()}"
        compose.onNodeWithText("收件人（每行一个）").performTextReplacement("Test, Recipient <recipient@example.test>")
        compose.onNodeWithText("主题").performTextInput(subject)
        compose.onNodeWithText("邮件正文").performTextInput("仅发送给本机模拟 Graph 服务。\n这不是一封真实邮件。")
        click("保存 Hub 草稿")
        compose.waitUntil(30000) { shown("编辑草稿") }
        val draft = runBlocking { repo.snapshots("mail") }.single { it.getString("kind") == "draft" && !it.getBoolean("deleted") && it.getJSONObject("data").getString("subject") == subject }
        val id = draft.getString("id")
        assertTrue(runBlocking { repo.snapshots("mail") }.none { it.getString("kind") == "operation" && it.getJSONObject("data").getJSONObject("action").optString("draft_id") == id })
        screenshot("mail-saved-hub-draft")
        compose.onNode(hasText("编辑草稿") and hasAnyAncestor(hasTestTag("mail-draft-$id"))).performScrollTo().performClick()
        compose.activityRule.scenario.recreate()
        compose.waitUntil(20000) { shown("发送邮件") }
        compose.onNodeWithText(subject).assertExists()
        click("发送邮件")
        compose.onNodeWithText("明确发送这封邮件？").assertExists()
        compose.onNodeWithText("确认").performClick()
        compose.waitUntil(30000) { shown("刷新操作结果") }
        var operation = runBlocking { repo.snapshots("mail") }.first { it.getString("kind") == "operation" && it.getJSONObject("data").getJSONObject("action").optString("draft_id") == id }
        repeat(12) {
            if (operation.getJSONObject("data").getString("state") == "in_flight") {
                click("刷新操作结果")
                compose.waitForIdle()
                operation = runBlocking { repo.snapshots("mail") }.first { it.getString("id") == operation.getString("id") }
            }
        }
        val expectedUnknown = InstrumentationRegistry.getArguments().getString("hubMailUnknown") == "true"
        val state = operation.getJSONObject("data").getString("state")
        if (expectedUnknown) assertEquals("unknown", state) else assertTrue("Unexpected operation state: $state", state in setOf("accepted", "confirmed"))
        assertEquals("Test, Recipient", operation.getJSONObject("data").getJSONObject("frozen_draft").getJSONArray("to").getJSONObject(0).getString("name"))
        screenshot(if (expectedUnknown) "mail-external-unknown" else "mail-explicit-send-operation")
        if (expectedUnknown) {
            runBlocking { repo.setPreference("test.mailUnknown.id", operation.getString("id")); repo.setPreference("test.mailUnknown.draft", id)
                repo.setPreference("test.mailUnknown.frozen", operation.getJSONObject("data").getJSONObject("frozen_draft").toString()) }
            compose.activityRule.scenario.recreate()
            compose.waitUntil(20000) { shown("操作") }
            click("操作")
            click("刷新操作结果")
            val still = runBlocking { repo.snapshots("mail") }.first { it.getString("id") == operation.getString("id") }
            assertEquals("unknown", still.getJSONObject("data").getString("state"))
        }
    }
}
