package dev.personalhub.mail

import android.graphics.Bitmap
import android.os.SystemClock
import androidx.compose.ui.test.*
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import java.io.File
import java.net.URI

/** Mock provider only. Graph uses the installed external system browser via ACTION_VIEW. */
class MailAuthorizationUiTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val system by lazy { NativeSystemUi() }
    private val repo get() = (compose.activity.application as Application).repository
    private fun shown(text: String) = compose.onAllNodesWithText(text).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
    private fun click(text: String) { compose.onNodeWithText(text).performScrollTo().performClick() }
    private fun accounts() = runBlocking { repo.snapshots("mail") }.filter { it.getString("kind") == "account" && !it.getBoolean("deleted") }
    private fun login(): String {
        val args = InstrumentationRegistry.getArguments()
        val origin = requireNotNull(args.getString("hubOrigin"))
        require(URI(origin).host in setOf("127.0.0.1", "localhost", "::1", "10.0.2.2")) { "Only the isolated loopback fixture is permitted" }
        val key = requireNotNull(args.getString("hubAccessKey"))
        compose.waitUntil(60000) { repo.state.value.connected || shown("服务器地址") }
        if (!repo.state.value.connected) {
            compose.onNodeWithText("服务器地址").performTextReplacement(origin)
            compose.onNodeWithText("站点访问密钥").performTextReplacement(key)
            click("登录并同步")
        }
        compose.waitUntil(60000) { repo.state.value.baselineReady && !repo.state.value.syncing }
        compose.waitUntil(30000) { compose.onAllNodes(hasText("查找 / 刷新") and isEnabled()).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
        val config = runBlocking { repo.get("/mail/config") }
        assertTrue(config.getBoolean("graph")); assertTrue(config.getBoolean("credentials_ready"))
        val peer = config.getJSONArray("cloud_origins").getString(0)
        require(URI(peer).host in setOf("127.0.0.1", "localhost", "::1", "10.0.2.2")) { "Mock source must be loopback" }
        assertEquals("outlook@example.test", accounts().single { it.getString("id") == "preview-outlook" }.getJSONObject("data").getString("address"))
        click("邮箱")
        return peer
    }
    private fun screenshot(name: String) {
        val dir = File(instrumentation.targetContext.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val bitmap = checkNotNull(instrumentation.uiAutomation.takeScreenshot())
        try { File(dir, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) } } finally { bitmap.recycle() }
    }
    private fun accountCreationFailure(label: String, cause: Throwable): Nothing {
        val dir = File(instrumentation.targetContext.getExternalFilesDir(null), "diagnostics").apply { mkdirs() }
        val name = "mail-account-create-${SystemClock.uptimeMillis()}"
        // This helper runs before source credentials are entered; log only public fixture account fields.
        val tree = runCatching { compose.onRoot(useUnmergedTree = true).printToString() }.getOrElse { "Compose tree unavailable: ${it.javaClass.simpleName}" }
        val summaries = accounts().joinToString("\n") { snapshot ->
            val data = snapshot.getJSONObject("data")
            "id=${snapshot.getString("id")} label=${data.optString("label")} provider=${data.optString("provider")} status=${data.optString("status")}"
        }
        val evidence = "Expected new account: $label\nSync status: ${repo.state.value.status}\nAccounts:\n$summaries\nSemantics (including notice):\n$tree"
        File(dir, "$name.txt").writeText(evidence)
        screenshot(name)
        throw AssertionError("Account creation did not return the exact expected label; see diagnostics/$name.txt and screenshots/$name.png\n$evidence", cause)
    }
    private fun createAccount(label: String, cloudOrigin: String? = null, provider: String = "graph"): JSONObject {
        compose.waitUntil(20000) { compose.onAllNodes(hasText("添加邮箱") and isEnabled()).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
        click("添加邮箱")
        compose.waitUntil(20000) { compose.onAllNodes(hasText("邮箱显示名称") and isEnabled()).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
        val emptyLabel = compose.onNodeWithText("邮箱显示名称").fetchSemanticsNode().config[SemanticsProperties.EditableText].text
        assertEquals("Every new account must start with an empty form", "", emptyLabel)
        compose.onNodeWithText("邮箱显示名称").performTextInput(label)
        if (provider == "gmail") {
            click("来源：Outlook / Microsoft Graph")
            compose.onNodeWithText("Gmail").performClick()
        } else if (cloudOrigin != null) {
            click("来源：Outlook / Microsoft Graph")
            compose.onNodeWithText("cloud-mail").performClick()
            click("服务器允许的来源：请选择")
            compose.onNodeWithText(cloudOrigin).performClick()
        }
        compose.activityRule.scenario.recreate()
        compose.waitUntil(20000) { shown("邮箱显示名称") }
        assertEquals(label, compose.onNodeWithText("邮箱显示名称").fetchSemanticsNode().config[SemanticsProperties.EditableText].text)
        if (cloudOrigin != null) compose.onNodeWithText("服务器允许的来源：$cloudOrigin").assertExists()
        click("保存邮箱设置")
        try {
            compose.waitUntil(30000) { shown(label) && shown("添加邮箱") }
        } catch (failure: ComposeTimeoutException) {
            accountCreationFailure(label, failure)
        }
        return accounts().single { it.getJSONObject("data").getString("label") == label }
    }
    private fun authorize(account: JSONObject) {
        compose.onNode(hasText("授权连接") and hasAnyAncestor(hasTestTag("mail-account-${account.getString("id")}"))).performScrollTo().performClick()
    }
    @Test fun graphSystemBrowserCallbackAndCloudSameSessionChoice() {
        val peer = login()
        val suffix = System.nanoTime().toString()
        val graph = createAccount("Android Graph 授权验收 $suffix")
        authorize(graph)
        val deadline = SystemClock.uptimeMillis() + 30000
        var graphReady = false
        while (!graphReady && SystemClock.uptimeMillis() < deadline) {
            graphReady = runBlocking { repo.get("/mail/accounts/${graph.getString("id")}") }.getJSONObject("mail").getJSONObject("data").getString("status") == "ready"
            if (!graphReady) SystemClock.sleep(200)
        }
        assertTrue("System browser callback did not finish; reverse the mock peer port ${URI(peer).port}", graphReady)
        screenshot("mail-graph-system-browser-callback")
        if (system.packageName != "dev.personalhub.mail") {
            system.waitText(Regex("返回.*App|.*返回.*邮件.*"), 3000)?.let(system::click)
        }
        check(system.waitPackage("dev.personalhub.mail", timeout = 10000)) { "Return from system browser to native App failed" }
        assertTrue("OAuth must return through the fixed native link", compose.activity.authorizationReturn > 0)
        compose.waitUntil(10000) { compose.onAllNodes(hasText("核对账户状态") and isEnabled()).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
        click("核对账户状态")
        compose.waitUntil(20000) { accounts().single { it.getString("id") == graph.getString("id") }.getJSONObject("data").getString("status") == "ready" }
        compose.onNodeWithText(graph.getJSONObject("data").getString("label")).performScrollTo()
        screenshot("mail-graph-account-ready")

        val cloud = createAccount("Android Cloud 授权验收 $suffix", peer)
        authorize(cloud)
        compose.waitUntil(10000) { shown("来源登录密码") }
        compose.onNodeWithText("来源登录邮箱").performTextInput("owner@example.test")
        // This is the public synthetic constant in tests/support/mail_provider/cloud.rs, never a real mailbox password.
        compose.onNodeWithText("来源登录密码").performTextInput("isolated-cloud-login-password")
        click("授权并读取可选邮箱")
        compose.waitUntil(30000) { shown("first@example.test · First") && shown("second@example.test · Second") }
        screenshot("mail-cloud-one-time-choices")
        click("first@example.test · First")
        compose.waitUntil(20000) { shown("添加邮箱") && !shown("first@example.test · First") }
        val connected = accounts().single { it.getString("id") == cloud.getString("id") }.getJSONObject("data")
        assertEquals("ready", connected.getString("status")); assertEquals("11", connected.getString("remote_id")); assertEquals("first@example.test", connected.getString("address"))
        assertFalse(runBlocking { repo.retainedDrafts() }.any { it.payload.contains("isolated-cloud-login-password") })
        assertFalse(runBlocking { repo.requestHistory() }.any { it.body.contains("isolated-cloud-login-password") })
        compose.onNodeWithText(cloud.getJSONObject("data").getString("label")).performScrollTo()
        screenshot("mail-cloud-account-ready")
    }

    @Test fun gmailReturnsToAppAndDisconnectPreservesMailBeforeReauthorization() {
        login()
        assertTrue(runBlocking { repo.get("/mail/config") }.getBoolean("gmail"))
        val gmail = createAccount("Android Gmail 授权验收 ${System.nanoTime()}", provider = "gmail")
        authorize(gmail)
        fun waitReady() {
            compose.waitUntil(30000) {
                runBlocking { repo.get("/mail/accounts/${gmail.getString("id")}") }.getJSONObject("mail").getJSONObject("data").getString("status") == "ready"
            }
            if (system.packageName != "dev.personalhub.mail") system.waitText(Regex("返回.*App|.*返回.*邮件.*"), 3000)?.let(system::click)
            check(system.waitPackage("dev.personalhub.mail", timeout = 10000))
            assertTrue(compose.activity.authorizationReturn > 0)
            compose.waitUntil(10000) { compose.onAllNodes(hasText("核对账户状态") and isEnabled()).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty() }
            click("核对账户状态")
            compose.waitUntil(20000) { accounts().single { it.getString("id") == gmail.getString("id") }.getJSONObject("data").getString("status") == "ready" }
        }
        waitReady()
        val retained = runBlocking { repo.snapshots("mail") }.filter { it.getString("kind") in setOf("message", "draft", "operation") }.map { it.getString("id") }.toSet()
        compose.onNode(hasText("断开授权") and hasAnyAncestor(hasTestTag("mail-account-${gmail.getString("id")}"))).performScrollTo().performClick()
        compose.onNodeWithText("确认").performClick()
        compose.waitUntil(20000) { accounts().single { it.getString("id") == gmail.getString("id") }.getJSONObject("data").getString("status") != "ready" }
        val after = runBlocking { repo.snapshots("mail") }.filter { it.getString("kind") in setOf("message", "draft", "operation") }.map { it.getString("id") }.toSet()
        assertEquals(retained, after)
        screenshot("mail-gmail-disconnected-retained")
        compose.onNode(hasText("重新授权") and hasAnyAncestor(hasTestTag("mail-account-${gmail.getString("id")}"))).performScrollTo().performClick()
        waitReady()
        screenshot("mail-gmail-reauthorized-native")
    }
}
