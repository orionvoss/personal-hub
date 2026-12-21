package dev.personalhub.vault

import android.content.Context
import android.graphics.Bitmap
import android.os.SystemClock
import android.view.Choreographer
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.Proxy
import java.net.URL
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.json.JSONObject
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Requires the dedicated synthetic Rust fixture; recognizes only this test's two mock master passwords. */
@RunWith(AndroidJUnit4::class)
class VaultUiTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()
    private val master = "phubk2_" + "01".repeat(32)
    private val nextMaster = "phubk2_" + "02".repeat(32)

    private fun waitFor(text: String, timeout: Long = 45000) {
        rule.waitUntil(timeout) { rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }
    }
    private fun exists(text: String) = rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
    private fun click(text: String) {
        val node = rule.onNodeWithText(text)
        try { node.performScrollTo() } catch (_: AssertionError) { /* Dialog action buttons have no scroll ancestor. */ }
        node.performClick()
    }
    private fun enter(label: String, value: String) { rule.onNodeWithText(label).performScrollTo().performTextReplacement(value) }
    private fun hideKeyboard() {
        rule.runOnUiThread {
            (rule.activity.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager)
                .hideSoftInputFromWindow(rule.activity.window.decorView.windowToken, 0)
        }
        rule.waitForIdle()
    }
    private fun screenshot(name: String) {
        hideKeyboard()
        // This is instrumented synthetic-data evidence. Production always sets FLAG_SECURE.
        rule.runOnUiThread { rule.activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
        try {
            rule.waitUntil(5000) { rule.activity.hasWindowFocus() }
            val frames = CountDownLatch(1)
            rule.runOnUiThread { Choreographer.getInstance().postFrameCallback { Choreographer.getInstance().postFrameCallback { frames.countDown() } } }
            check(frames.await(5, TimeUnit.SECONDS)) { "Window did not draw after temporary screenshot permission" }
            SystemClock.sleep(650)
            val instrumentation = InstrumentationRegistry.getInstrumentation()
            var capture: Bitmap? = null
            for (attempt in 0..2) {
                val image = instrumentation.uiAutomation.takeScreenshot() ?: error("Screenshot unavailable")
                var samples = 0; var visible = 0
                for (y in 0 until image.height step 24) for (x in 0 until image.width step 24) {
                    samples++; if ((image.getPixel(x, y) and 0x00ffffff) != 0) visible++
                }
                if (visible * 20 > samples) { capture = image; break }
                image.recycle(); SystemClock.sleep(350)
            }
            val bitmap = capture ?: error("Screenshot remained black; refusing false visual evidence")
            val destination = File(instrumentation.targetContext.getExternalFilesDir(null), "screenshots/$name.png")
            destination.parentFile!!.mkdirs()
            FileOutputStream(destination).use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
            bitmap.recycle()
        } finally { rule.runOnUiThread { rule.activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE) } }
    }

    @Test fun initializesEditsRestoresEncryptedDraftRewrapsAndDeletesThroughNativeUi() {
        val arguments = InstrumentationRegistry.getArguments()
        val origin = arguments.getString("hubOrigin") ?: error("Supply isolated hubOrigin")
        val accessKey = arguments.getString("hubAccessKey") ?: error("Supply synthetic hubAccessKey")
        require(origin.startsWith("http://127.0.0.1:")) { "UI test requires the isolated ADB-reversed loopback server" }
        if (arguments.getString("hubLogin") == "true") runBlocking {
            (rule.activity.application as Application).repository.login(origin, accessKey)
        }
        rule.waitUntil(45000) { listOf("登录并同步", "初始化密码库", "在本机解锁", "新建条目").any(::exists) }
        if (exists("登录并同步")) {
            enter("服务器地址", origin); enter("站点访问密钥", accessKey); click("登录并同步")
        }
        rule.waitUntil(45000) { listOf("初始化密码库", "在本机解锁", "新建条目").any(::exists) }
        if (exists("新建条目")) click("立即锁定")
        val activeMaster = if (exists("初始化密码库")) {
            screenshot("vault-01-locked")
            enter("设置Hub 访问密钥", master); enter("确认Hub 访问密钥", master); click("初始化密码库")
            master
        } else {
            val verifier = VaultFixturePeer(origin, accessKey)
            try {
                val header = verifier.request("/vault/header").getJSONObject("vault").getJSONObject("data")
                listOf(master, nextMaster).firstOrNull { candidate ->
                    try { VaultCrypto.unlock(candidate.toCharArray(), header).close(); true } catch (_: Exception) { false }
                } ?: error("Existing fixture vault has an unknown master password; refusing to modify it")
            } finally { verifier.close() }
        }
        val changedMaster = if (activeMaster == master) nextMaster else master
        val title = "Android device vault fixture ${VaultCrypto.id().take(8)}"
        val editedUser = "fixture-user-edited-${VaultCrypto.id().take(8)}"
        var currentItemId = ""
        waitFor("在本机解锁"); screenshot("vault-01-locked"); enter("Hub 访问密钥", activeMaster); click("在本机解锁")
        waitFor("新建条目"); click("新建条目")
        enter("标题", title)
        enter("用户名", "fixture-user")
        enter("密码", "fixture-secret-never-real")
        enter("网址", "https://example.invalid/login")
        enter("备注", "Device UI creation")
        enter("标签，用英文逗号分隔", "test, android")
        rule.onNodeWithText("标题").performScrollTo(); screenshot("vault-02-editor")
        click("明确提交到服务器")
        waitFor("新建条目"); waitFor(title); screenshot("vault-03-list")
        click(title)
        enter("用户名", editedUser)
        enter("备注", "Device UI server edit")
        click("明确提交到服务器")
        waitFor("新建条目"); waitFor(editedUser)

        // A second independent program identity changes the same ciphertext while this UI keeps its old base.
        val peer = VaultFixturePeer(origin, accessKey)
        try {
            val header = peer.request("/vault/header").getJSONObject("vault").getJSONObject("data")
            val secret = VaultCrypto.unlock(activeMaster.toCharArray(), header)
            try {
                val snapshot = peer.items().single {
                    VaultCrypto.decrypt(secret, header, it.getString("id"), it.getJSONObject("data")).getString("title") == title
                }
                val itemId = snapshot.getString("id")
                currentItemId = itemId
                click(title)
                enter("备注", "Explicit local field choice")
                val remote = VaultCrypto.decrypt(secret, header, itemId, snapshot.getJSONObject("data")).put("note", "Remote ciphertext candidate")
                peer.request("/vault/items/$itemId", "PUT", JSONObject().put("request_id", VaultCrypto.id())
                    .put("base_version", snapshot.getLong("version")).put("data", VaultCrypto.encrypt(secret, header, itemId, remote)))
                click("明确提交到服务器"); waitFor("对象已有更新")
                click("返回"); click("放弃修改"); waitFor("新建条目")
                val chosen = peer.request("/vault/items/$itemId").getJSONObject("vault")
                check(VaultCrypto.decrypt(secret, header, itemId, chosen.getJSONObject("data")).getString("note") == "Remote ciphertext candidate")
            } finally { secret.close() }
        } finally { peer.close() }

        // Locking clears unsaved plaintext.
        click(title)
        enter("备注", "unsaved-private-edit")
        hideKeyboard(); rule.activityRule.scenario.recreate()
        waitFor("在本机解锁")
        rule.onAllNodesWithText(editedUser).assertCountEquals(0)
        screenshot("vault-04-recreated-locked")
        enter("Hub 访问密钥", activeMaster); click("在本机解锁"); waitFor("新建条目")
        rule.onAllNodesWithText("unsaved-private-edit").assertCountEquals(0)

        click("修改Hub 访问密钥")
        enter("当前Hub 访问密钥", activeMaster); enter("新Hub 访问密钥", changedMaster); enter("确认新Hub 访问密钥", changedMaster)
        click("确认变更"); waitFor("在本机解锁")
        enter("Hub 访问密钥", activeMaster); click("在本机解锁"); waitFor("Hub 访问密钥不正确或密码库数据已损坏")
        enter("Hub 访问密钥", changedMaster); click("在本机解锁"); waitFor("新建条目")
        click(title)
        rule.onNodeWithText("备注").performScrollTo().assertTextContains("Encrypted draft survives activity recreation")
        click("返回"); click("放弃修改"); waitFor("新建条目")
        click("立即锁定"); waitFor("在本机解锁")
        enter("Hub 访问密钥", changedMaster); click("在本机解锁"); waitFor("新建条目")
        screenshot("vault-05-rewrapped-list")
        click(title); click("删除条目"); click("确认删除")
        waitFor("服务器已确认删除")
        rule.onAllNodesWithText(title).assertCountEquals(0)
        click("立即锁定"); waitFor("在本机解锁")
    }
}

/** Independent fixture identity; only simulated data, no real mailbox or personal credentials. */
private class VaultFixturePeer(private val origin: String, accessKey: String) : AutoCloseable {
    private var token = ""
    private var generation = ""
    private val snapshots = linkedMapOf<String, JSONObject>()
    init {
        val login = request("/auth/login", "POST", JSONObject().put("auth_key", dev.personalhub.shared.HubKey.auth(accessKey)).put("program", true).put("sync_scope", "vault"), login = true)
        token = login.getString("session_token")
        generation = request("/devices/me", discovery = true).getString("sync_generation")
        var cursor = 0L
        do {
            val page = request("/sync/modules/vault/changes?after=$cursor&limit=100")
            val changes = page.getJSONArray("changes")
            for (i in 0 until changes.length()) {
                val snapshot = changes.getJSONObject(i).getJSONObject("vault")
                snapshots[snapshot.getString("id")] = snapshot
            }
            cursor = page.getLong("next_cursor")
        } while (page.getBoolean("has_more"))
    }
    fun items(): List<JSONObject> = snapshots.values.filter { it.getString("kind") == "item" && !it.getBoolean("deleted") }
    fun request(path: String, method: String = "GET", body: JSONObject? = null, login: Boolean = false, discovery: Boolean = false): JSONObject {
        val connection = URL(origin + path).openConnection(Proxy.NO_PROXY) as HttpURLConnection
        try {
            connection.requestMethod = method; connection.connectTimeout = 12000; connection.readTimeout = 45000
            connection.instanceFollowRedirects = false
            connection.setRequestProperty("Origin", origin)
            if (login) connection.setRequestProperty("X-Personal-Hub-Login", "1") else connection.setRequestProperty("Authorization", "Bearer $token")
            if (!login && !discovery) {
                connection.setRequestProperty("X-Personal-Hub-Sync-Protocol", "15")
                connection.setRequestProperty("X-Personal-Hub-Generation", generation)
                if (path.startsWith("/sync/modules/")) connection.setRequestProperty("X-Personal-Hub-Module-Sync-Protocol", "2")
            }
            if (body != null) {
                val bytes = body.toString().toByteArray(Charsets.UTF_8)
                connection.doOutput = true; connection.setRequestProperty("Content-Type", "application/json")
                connection.setFixedLengthStreamingMode(bytes.size); connection.outputStream.use { it.write(bytes) }
            }
            check(connection.responseCode in 200..299) { "Synthetic vault peer HTTP ${connection.responseCode}" }
            return connection.inputStream.bufferedReader(Charsets.UTF_8).use { JSONObject(it.readText()) }
        } finally { connection.disconnect() }
    }
    override fun close() { try { request("/auth/logout", "POST", JSONObject()) } catch (_: Exception) { }; token = "" }
}
