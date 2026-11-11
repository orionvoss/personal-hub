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
import java.net.URI
import java.security.MessageDigest

/** Exercises native reading and the actual system document/share interfaces. */
class MailReadingUiTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val system by lazy { NativeSystemUi() }
    private val repo get() = (compose.activity.application as Application).repository
    private fun shown(text: String, partial: Boolean = false) = compose.onAllNodesWithText(text, substring = partial).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
    private fun click(text: String) { compose.onNodeWithText(text).performScrollTo().performClick() }
    private fun login() {
        val args = InstrumentationRegistry.getArguments()
        val origin = requireNotNull(args.getString("hubOrigin")); require(URI(origin).host in setOf("127.0.0.1", "localhost", "::1", "10.0.2.2"))
        val key = requireNotNull(args.getString("hubAccessKey"))
        compose.waitUntil(60000) { repo.state.value.connected || shown("服务器地址") }
        if (!repo.state.value.connected) {
            compose.onNodeWithText("服务器地址").performTextReplacement(origin)
            compose.onNodeWithText("站点访问密钥").performTextReplacement(key)
            click("登录并同步")
        }
        compose.waitUntil(60000) { repo.state.value.baselineReady && !repo.state.value.syncing }
        compose.waitUntil(30000) { compose.onAllNodes(hasText("查找 / 刷新") and isEnabled()).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
        val account = runBlocking { repo.snapshots("mail") }.single { it.getString("id") == "preview-outlook" }
        assertEquals("outlook@example.test", account.getJSONObject("data").getString("address"))
    }
    private fun screenshot(name: String) {
        val dir = File(instrumentation.targetContext.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val bitmap = checkNotNull(instrumentation.uiAutomation.takeScreenshot())
        try { File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) } } finally { bitmap.recycle() }
    }
    @Test fun nativeBodyAttachmentDownloadAndShare() {
        login()
        compose.onNodeWithText("查找主题、地址、正文或标签").performTextReplacement("Graph g1")
        click("查找 / 刷新")
        compose.waitUntil(30000) { shown("Graph g1", true) }
        val message = runBlocking { repo.snapshots("mail") }.single { it.getString("kind") == "message" && it.getJSONObject("data").getString("remote_id") == "g1" && it.getJSONObject("data").getString("account_id") == "preview-outlook" }
        compose.onNodeWithTag("mail-message-${message.getString("id")}").performScrollTo().performClick()
        compose.waitUntil(30000) { shown("Graph complete body", true) }
        assertFalse("Active HTML elements must not appear as body content", shown("untrusted()", true))
        screenshot("mail-native-message-detail")
        val f = message.getJSONObject("data").getJSONArray("attachments").getJSONObject(0)
        val expected = "graph attachment: actual isolated bytes".toByteArray(Charsets.UTF_8) + byteArrayOf(0, -1)
        val digest = MessageDigest.getInstance("SHA-256").digest(expected).joinToString("") { "%02x".format(it) }
        assertEquals(digest, f.getString("blob"))
        val exportName = "hub-mail-attachment-${System.nanoTime()}.bin"
        click("下载 / 导出")
        system.saveDocument(exportName)
        compose.waitUntil(20000) { shown("文件已导出。") }
        assertEquals(digest, system.shell("sha256sum /sdcard/Download/$exportName").trim().substringBefore(' '))
        click("分享")
        check(system.waitPackage("com.android.intentresolver", "android", timeout = 5000)) { "System share chooser did not open" }
        screenshot("mail-attachment-share-chooser")
        system.back()
        compose.waitUntil(10000) { shown("邮件详情") }
        click("回复")
        compose.waitUntil(10000) { shown("邮件正文") }
        compose.onNodeWithText("reply@example.test", substring = true).assertExists()
        compose.onNodeWithText("Re: Graph g1").assertExists()
        screenshot("mail-native-reply-editor")
        click("丢弃本机草稿")
        compose.onNodeWithText("确认").performClick()
        compose.waitUntil(10000) { shown("查找 / 刷新") }
    }
}
