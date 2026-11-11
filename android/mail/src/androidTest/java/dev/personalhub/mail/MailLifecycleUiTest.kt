package dev.personalhub.mail

import android.graphics.Bitmap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import dev.personalhub.shared.HubException
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import java.io.File
import java.net.URI

/** Three invocations deliberately separated by a real network cut and adb force-stop. */
class MailLifecycleUiTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val repo get() = (compose.activity.application as Application).repository
    private val system by lazy { NativeSystemUi() }
    private val fixtureId get() = requireNotNull(InstrumentationRegistry.getArguments().getString("hubFixtureId"))
    private val subject get() = "Android 邮件离线恢复 $fixtureId"
    private val body get() = "断网编辑仍保留；重启不会发送。$fixtureId"
    private fun shown(text: String) = compose.onAllNodesWithText(text).fetchSemanticsNodes(atLeastOneRootRequired = false).isNotEmpty()
    private fun click(text: String) = compose.onNodeWithText(text).performScrollTo().performClick()
    private fun ready() {
        require(fixtureId.matches(Regex("[A-Za-z0-9_-]{1,64}")))
        val origin = requireNotNull(InstrumentationRegistry.getArguments().getString("hubOrigin"))
        require(URI(origin).host == "127.0.0.1")
        compose.waitUntil(30000) { repo.state.value.connected && shown("写邮件") }
        assertEquals("The cut port must belong to this App's actual fixture", origin, repo.state.value.origin)
    }
    private fun screenshot(name: String) {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val directory = File(context.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val bitmap = checkNotNull(InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot())
        try { File(directory, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) } } finally { bitmap.recycle() }
    }
    @Test fun prepareLocalDraft() {
        ready()
        assertNull("Keep any unrelated draft; this scenario requires an empty current editor", runBlocking { repo.draft(MAIL_DRAFT) })
        click("写邮件")
        compose.onNodeWithText("主题").performTextReplacement(subject)
        compose.onNodeWithText("邮件正文").performTextReplacement("联网时只准备本机草稿")
        click("保存到本机")
        compose.waitUntil(10000) { runBlocking { repo.draft(MAIL_DRAFT) }?.optString("subject") == subject }
        click("返回邮件")
        screenshot("mail-lifecycle-prepared")
    }
    @Test fun editOfflineAcrossBackgroundAndRecreation() {
        ready()
        val failure = runCatching { runBlocking { repo.get("/mail/config") } }.exceptionOrNull()
        assertTrue("The real fixture connection must be cut", failure is HubException && failure.code == "network")
        assertTrue(repo.state.value.offline)
        click("恢复写信草稿")
        compose.waitUntil(10000) { shown(subject) }
        compose.onNodeWithText("邮件正文").performTextReplacement(body)
        click("保存到本机")
        system.shell("input keyevent KEYCODE_HOME")
        system.shell("am start -n dev.personalhub.mail/.MainActivity")
        check(system.waitPackage("dev.personalhub.mail"))
        compose.activityRule.scenario.recreate()
        compose.waitUntil(10000) { shown(body) }
        assertEquals(body, runBlocking { repo.draft(MAIL_DRAFT) }!!.getString("body"))
        assertTrue(runBlocking { repo.requestHistory() }.none { it.body.contains(fixtureId) })
        screenshot("mail-lifecycle-offline-recreated")
    }
    @Test fun retainedAfterActualProcessDeathWithoutSending() {
        ready()
        click("恢复写信草稿")
        compose.waitUntil(10000) { shown(subject) && shown(body) }
        assertEquals(body, runBlocking { repo.draft(MAIL_DRAFT) }!!.getString("body"))
        assertTrue(runBlocking { repo.requestHistory() }.none { it.body.contains(fixtureId) })
        assertTrue(runBlocking { repo.snapshots("mail") }.none { it.getString("kind") == "draft" && it.optJSONObject("data")?.optString("subject") == subject })
        screenshot("mail-lifecycle-after-process-death")
        click("丢弃本机草稿"); compose.onNodeWithText("确认").performClick()
        compose.waitUntil(10000) { runBlocking { repo.draft(MAIL_DRAFT) } == null }
    }
}
