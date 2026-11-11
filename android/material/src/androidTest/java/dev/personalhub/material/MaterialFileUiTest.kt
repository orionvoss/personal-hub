package dev.personalhub.material

import android.content.ContentValues
import android.graphics.Bitmap
import android.provider.MediaStore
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

/** Uses the real Android DocumentsUI and share chooser, without intent stubbing. */
class MaterialFileUiTest {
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
        compose.waitUntil(20000) { shown("新建文件") }
    }
    private fun screenshots(name: String) {
        val directory = File(instrumentation.targetContext.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val bitmap = checkNotNull(instrumentation.uiAutomation.takeScreenshot())
        try { File(directory, "$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) } } finally { bitmap.recycle() }
    }
    @Test fun fileUploadDownloadShareAndDeleteThroughSystemUi() {
        login()
        val suffix = System.nanoTime().toString()
        val sourceName = "hub-ui-source-$suffix.txt"
        val exportName = "hub-ui-export-$suffix.txt"
        val bytes = "资料原生文件验收\nExact bytes including \u0000 and UTF-8.\n".toByteArray(Charsets.UTF_8)
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        val resolver = instrumentation.targetContext.contentResolver
        val uri = checkNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, sourceName); put(MediaStore.MediaColumns.MIME_TYPE, "text/plain")
            put(MediaStore.MediaColumns.RELATIVE_PATH, "Download/"); put(MediaStore.MediaColumns.IS_PENDING, 1)
        }))
        resolver.openOutputStream(uri)!!.use { it.write(bytes) }
        resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        try {
            click("新建文件")
            click("选择文件")
            system.chooseDocument(sourceName)
            compose.waitUntil(20000) { shown("仅在本机，待上传", true) }
            screenshotDraft()
            click("上传文件")
            compose.waitUntil(30000) { shown("内容已上传，元数据待保存", true) }
            click("保存到服务器")
            compose.waitUntil(30000) { shown("资料详情") }
            val saved = runBlocking { repo.snapshots("material") }.single { !it.getBoolean("deleted") && it.getJSONObject("data").getString("title") == sourceName }
            val file = saved.getJSONObject("data").getJSONObject("file")
            assertEquals(digest, file.getString("hash")); assertEquals(bytes.size.toLong(), file.getLong("bytes"))
            screenshots("material-file-detail")
            click("下载 / 导出文件")
            system.saveDocument(exportName)
            compose.waitUntil(20000) { shown("文件已导出。") }
            assertEquals(digest, system.shell("sha256sum /sdcard/Download/$exportName").trim().substringBefore(' '))
            click("分享文件")
            check(system.waitPackage("com.android.intentresolver", "android", timeout = 5000)) { "System share chooser did not open" }
            screenshots("material-file-share-chooser")
            system.back()
            compose.waitUntil(10000) { shown("资料详情") }
            click("删除资料")
            compose.onNodeWithText("删除").performClick()
            compose.waitUntil(20000) { shown("新建文件") }
            assertTrue(runBlocking { repo.snapshots("material") }.single { it.getString("id") == saved.getString("id") }.getBoolean("deleted"))
        } finally { resolver.delete(uri, null, null) }
    }
    private fun screenshotDraft() { compose.waitForIdle(); screenshots("material-file-local-staging") }
}
