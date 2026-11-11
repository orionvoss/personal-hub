package dev.personalhub.material

import android.graphics.Bitmap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import java.io.File

/** Real Compose actions against an explicitly supplied isolated Rust fixture. */
class MaterialUiTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val repo get() = (compose.activity.application as Application).repository
    private fun shown(text: String) = compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
    private fun click(text: String) { compose.onNodeWithText(text).performScrollTo().performClick() }
    private fun login() {
        val args = InstrumentationRegistry.getArguments()
        val origin = requireNotNull(args.getString("hubOrigin")) { "Use the isolated UI fixture; hubOrigin is required" }
        require(java.net.URI(origin).host in setOf("127.0.0.1", "localhost", "::1", "10.0.2.2")) { "UI acceptance must target the isolated loopback fixture" }
        val key = requireNotNull(args.getString("hubAccessKey")) { "hubAccessKey is required" }
        if (args.getString("hubReattach") == "true") runBlocking { repo.login(origin, key, reattach = true) }
        compose.waitUntil(60000) { repo.state.value.connected || shown("服务器地址") }
        if (!repo.state.value.connected) {
            compose.onNodeWithText("服务器地址").performTextReplacement(origin)
            compose.onNodeWithText("站点访问密钥").performTextReplacement(key)
            click("登录并同步")
        }
        compose.waitUntil(60000) { repo.state.value.baselineReady && !repo.state.value.syncing }
        compose.waitUntil(20000) { shown("新建笔记") }
    }
    private fun screenshot(name: String) {
        compose.waitForIdle()
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val directory = File(instrumentation.targetContext.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val bitmap = checkNotNull(instrumentation.uiAutomation.takeScreenshot())
        try { File(directory, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) } } finally { bitmap.recycle() }
    }
    @Test fun noteBookmarkAndLocalDraftThroughNativeUi() {
        login()
        val suffix = System.nanoTime().toString()
        val title = "Android UI 验收笔记 $suffix"
        click("新建笔记")
        compose.onNodeWithText("标题").performTextInput(title)
        compose.onNodeWithText("正文").performTextInput("原生界面创建的隔离测试正文，保留精确换行。\n第二行。")
        click("保存到服务器")
        compose.waitUntil(30000) { shown("资料详情") }
        compose.onNodeWithText(title).assertExists()
        screenshot("material-note-detail")
        click("编辑资料")
        compose.onNodeWithText("正文").performTextReplacement("编辑后的隔离正文\n未修改分类和标签。")
        compose.activityRule.scenario.recreate()
        compose.waitUntil(20000) { shown("编辑笔记") }
        compose.onNodeWithText("编辑后的隔离正文\n未修改分类和标签。").assertExists()
        click("保存到服务器")
        compose.waitUntil(30000) { shown("资料详情") }
        val saved = runBlocking { repo.snapshots("material") }.single { !it.getBoolean("deleted") && it.getJSONObject("data").getString("title") == title }
        assertEquals(2L, saved.getLong("version"))
        assertEquals("编辑后的隔离正文\n未修改分类和标签。", saved.getJSONObject("data").getString("content"))
        click("返回资料列表")
        click("新建书签")
        compose.onNodeWithText("标题").performTextInput("Android UI 验收书签 $suffix")
        compose.onNodeWithText("网址").performTextInput("https://example.test/native-acceptance")
        compose.onNodeWithText("备注").performTextInput("只保存网址，不抓取外站。")
        click("保存到服务器")
        compose.waitUntil(30000) { shown("资料详情") }
        screenshot("material-bookmark-detail")
        click("返回资料列表")
        click("新建笔记")
        compose.onNodeWithText("标题").performTextInput("Android UI 验收本机草稿 $suffix")
        compose.onNodeWithText("正文").performTextInput("仅本机保存，未提交服务器。")
        click("保存到本机")
        compose.waitUntil(10000) { runBlocking { repo.draft(MATERIAL_DRAFT) }?.getString("content") == "仅本机保存，未提交服务器。" }
        assertTrue(runBlocking { repo.snapshots("material") }.none { !it.getBoolean("deleted") && it.getJSONObject("data").getString("title") == "Android UI 验收本机草稿 $suffix" })
        screenshot("material-local-draft")
        click("返回资料列表")
        click("恢复草稿")
        compose.onNodeWithText("仅本机保存，未提交服务器。").assertExists()
        click("丢弃本机草稿")
        compose.onNodeWithText("丢弃").performClick()
        compose.waitUntil(10000) { shown("新建笔记") }
    }
}
