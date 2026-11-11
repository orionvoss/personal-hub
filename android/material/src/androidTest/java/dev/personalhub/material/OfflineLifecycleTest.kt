package dev.personalhub.material

import android.graphics.Bitmap
import android.view.inputmethod.InputMethodManager
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.lifecycle.Lifecycle
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test

/** Run prepare with ADB reverse removed, force-stop the app, then restore with reverse restored. */
class OfflineLifecycleTest {
    @get:Rule val ui = createAndroidComposeRule<MainActivity>()
    private val repo get() = (ui.activity.application as Application).repository
    private val title = "Android 离线进程恢复验收"
    private val content = "只在本机保存；前后台、界面重建及进程终止不提交服务器。"
    private fun shown(value: String) = ui.onAllNodesWithText(value).fetchSemanticsNodes().isNotEmpty()
    private fun click(value: String) {
        ui.waitUntil(30000) { shown(value) }
        val node = ui.onNodeWithText(value)
        runCatching { node.performScrollTo() }
        node.performClick()
    }
    private fun hideKeyboard() {
        ui.runOnUiThread { ui.activity.getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(ui.activity.window.decorView.windowToken, 0) }
        ui.waitForIdle()
    }
    private fun assertNotSubmitted() = runBlocking {
        assertTrue(repo.snapshots("material").none { !it.getBoolean("deleted") && it.getJSONObject("data").getString("title") == title })
    }
    private fun evidence(name: String) {
        val folder = File(ui.activity.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val screenshot = checkNotNull(InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot())
        try { File(folder, "$name.png").outputStream().use { screenshot.compress(Bitmap.CompressFormat.PNG, 100, it) } }
        finally { screenshot.recycle() }
    }
    @Test fun prepareOfflineDraftAndBackground() {
        ui.waitUntil(60000) { repo.state.value.offline && !repo.state.value.syncing && shown("新建笔记") }
        assertTrue("This test needs the previously authenticated isolated material installation", repo.state.value.connected)
        assertTrue(runBlocking { repo.draft(MATERIAL_DRAFT) } == null)
        click("新建笔记")
        ui.onNodeWithText("标题").performTextInput(title)
        ui.onNodeWithText("正文").performTextInput(content)
        hideKeyboard(); click("保存到本机")
        ui.waitUntil(10000) { runBlocking { repo.draft(MATERIAL_DRAFT) }?.getString("content") == content }
        assertNotSubmitted()
        ui.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        ui.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        ui.waitUntil(10000) { shown(content) }
        ui.activityRule.scenario.recreate()
        ui.waitUntil(10000) { shown(content) }
        hideKeyboard(); evidence("material-offline-background-rebuild")
        click("返回资料列表")
        click("恢复草稿")
        ui.onNodeWithText(content).assertExists()
    }
    @Test fun restoreAfterProcessTermination() {
        ui.waitUntil(60000) { repo.state.value.connected && !repo.state.value.syncing && shown("新建笔记") }
        assertNotSubmitted()
        click("恢复草稿")
        ui.onNodeWithText(title).assertExists()
        ui.onNodeWithText(content).assertExists()
        hideKeyboard(); evidence("material-after-process-restart")
        click("丢弃本机草稿"); click("丢弃")
        ui.waitUntil(10000) { runBlocking { repo.draft(MATERIAL_DRAFT) } == null }
        assertNotSubmitted()
    }
}
