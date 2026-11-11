package dev.personalhub.mail

import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import java.net.URI

/** Run only after MailUiTest with a single dropped mock send response, then adb force-stop. */
class MailUnknownRecoveryUiTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    @Test fun processRestartDoesNotRequeueUnknownSend() {
        val origin = requireNotNull(InstrumentationRegistry.getArguments().getString("hubOrigin"))
        require(URI(origin).host == "127.0.0.1")
        val repo = (compose.activity.application as Application).repository
        compose.waitUntil(30000) { repo.state.value.connected && repo.state.value.baselineReady && !repo.state.value.syncing }
        val id = requireNotNull(runBlocking { repo.preference("test.mailUnknown.id") })
        val draft = requireNotNull(runBlocking { repo.preference("test.mailUnknown.draft") })
        val frozen = requireNotNull(runBlocking { repo.preference("test.mailUnknown.frozen") })
        runBlocking { repo.synchronize() }
        val operations = runBlocking { repo.snapshots("mail") }.filter { it.getString("kind") == "operation" && it.getJSONObject("data").getJSONObject("action").let { a -> a.optString("type") == "send" && a.optString("draft_id") == draft } }
        assertEquals(1, operations.size)
        val retained = operations.single()
        assertEquals(id, retained.getString("id")); assertEquals("unknown", retained.getJSONObject("data").getString("state"))
        assertEquals(frozen, retained.getJSONObject("data").getJSONObject("frozen_draft").toString())
        compose.onNodeWithText("操作").performScrollTo().performClick()
        compose.onNodeWithText("刷新操作结果").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("mail-operation-$id").assertExists()
    }
}
