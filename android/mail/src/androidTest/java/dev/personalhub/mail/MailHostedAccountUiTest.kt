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

/** Actual isolated Mox provisioning through the native page; never accepts a public test origin. */
class MailHostedAccountUiTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val repo get() = (compose.activity.application as Application).repository
    private fun shown(text: String) = compose.onAllNodesWithText(text).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
    private fun click(text: String) = compose.onNodeWithText(text).performScrollTo().performClick()
    private fun accounts() = runBlocking { repo.snapshots("mail") }.filter { it.getString("kind") == "account" && !it.getBoolean("deleted") }
    @Test fun createsOwnedAddressAndReconnectsWithoutExposingCredential() {
        val args = InstrumentationRegistry.getArguments()
        val origin = requireNotNull(args.getString("hubOrigin")); require(URI(origin).host == "127.0.0.1")
        val key = requireNotNull(args.getString("hubAccessKey"))
        if (args.getString("hubReattach") == "true") runBlocking { repo.login(origin, key, reattach = true) }
        compose.waitUntil(30000) { repo.state.value.connected && repo.state.value.baselineReady && !repo.state.value.syncing }
        val config = runBlocking { repo.get("/mail/config") }
        assertTrue(config.getBoolean("hosted")); assertTrue(config.getBoolean("hosted_provisioning"))
        val domain = config.getJSONArray("hosted_domains").getString(0)
        require(domain.endsWith(".test") || domain.endsWith(".localhost") || domain == "localhost")
        val suffix = System.nanoTime().toString()
        val label = "Android 自建开户 $suffix"
        val localPart = "android-$suffix"
        click("邮箱"); click("添加邮箱")
        compose.waitUntil(10000) { shown("邮箱显示名称") }
        compose.onNodeWithText("邮箱显示名称").performTextInput(label)
        click("来源：Outlook / Microsoft Graph")
        compose.onNode(hasText("自建域名邮箱") and hasAnyAncestor(isPopup())).performClick()
        click("保存邮箱设置")
        compose.waitUntil(20000) { accounts().any { it.getJSONObject("data").getString("label") == label } }
        val id = accounts().single { it.getJSONObject("data").getString("label") == label }.getString("id")
        val card = hasAnyAncestor(hasTestTag("mail-account-$id"))
        compose.onNode(hasText("创建 / 连接邮箱") and card).performScrollTo().performClick()
        compose.waitUntil(10000) { shown("邮箱地址前缀") }
        val originalVersion = accounts().single { it.getString("id") == id }.getLong("version")
        compose.onNodeWithText("邮箱地址前缀").performTextInput("occupied")
        click("创建邮箱地址"); compose.onNodeWithText("确认").performClick()
        compose.waitUntil(20000) { shown(mailErrorText("mail_hosted_address_in_use")) && !repo.state.value.pending }
        assertEquals(originalVersion, accounts().single { it.getString("id") == id }.getLong("version"))
        compose.onNodeWithText("邮箱地址前缀").performTextReplacement(localPart)
        compose.activityRule.scenario.recreate()
        compose.waitUntil(10000) { shown(localPart) }
        click("创建邮箱地址"); compose.onNodeWithText("确认").performClick()
        compose.waitUntil(45000) { accounts().single { it.getString("id") == id }.getJSONObject("data").getString("status") == "ready" }
        val account = accounts().single { it.getString("id") == id }.getJSONObject("data")
        assertEquals("$localPart@$domain", account.getString("address"))
        assertEquals("hosted", account.getString("provider"))
        val provision = runBlocking { repo.requestHistory() }.single { it.path == "/mail/accounts/$id/hosted/provision" && it.state == "confirmed" }
        assertFalse(provision.body.contains("password")); assertTrue(provision.body.contains("request_id"))
        compose.onNode(hasText("重新连接") and card).performScrollTo().performClick()
        compose.waitUntil(10000) { shown("自建邮箱访问密码") }
        click("连接已有邮箱") // Server-held identity, not an empty-password login to Mox.
        compose.waitUntil(20000) { shown("添加邮箱") && accounts().single { it.getString("id") == id }.getJSONObject("data").getString("status") == "ready" }
        compose.onNodeWithTag("mail-account-$id").performScrollTo()
        val directory = File(InstrumentationRegistry.getInstrumentation().targetContext.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val bitmap = checkNotNull(InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot())
        try { File(directory, "mail-hosted-created-native.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) } } finally { bitmap.recycle() }
    }
}
