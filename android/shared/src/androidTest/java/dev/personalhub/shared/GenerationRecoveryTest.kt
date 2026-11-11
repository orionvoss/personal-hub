package dev.personalhub.shared

import android.os.Bundle
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** Two explicitly selected phases around the normal Rust backup/check/restore CLI fixture. */
@RunWith(AndroidJUnit4::class)
class GenerationRecoveryTest {
    private lateinit var origin: String
    private lateinit var accessKey: String
    private lateinit var fixtureId: String
    private lateinit var context: IsolatedHubContext
    private var proxy: RecoveryProxy? = null
    private var repo: HubRepository? = null

    @Before fun setup() {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue("Run these phases explicitly against scripts/android-recovery-fixture.sh", args.getString("hubFixtureId") != null)
        fixtureId = args.getString("hubFixtureId")!!
        require(fixtureId.matches(Regex("[A-Za-z0-9_-]{1,64}")))
        origin = args.getString("hubOrigin") ?: error("Supply isolated hubOrigin")
        accessKey = args.getString("hubAccessKey") ?: error("Supply fixture mock access key")
        require(origin.startsWith("http://127.0.0.1:"))
        val base = InstrumentationRegistry.getInstrumentation().targetContext
        context = IsolatedHubContext(base, File(base.noBackupFilesDir, "generation-fixture-$fixtureId"))
        val port = args.getString("hubProxyPort")?.toInt() ?: 34992
        require(port in 1024..65535)
        proxy = RecoveryProxy(origin, port)
    }
    @After fun close() { repo?.db?.close(); proxy?.close() }
    private suspend fun failure(action: suspend () -> Unit): Exception {
        try { action() } catch (error: Exception) { return error }
        throw AssertionError("Expected the recovery boundary to reject this operation")
    }
    private fun mutation(id: String): JSONObject = json("request_id" to newId(), "id" to id, "base_version" to 0, "title" to "Synthetic generation recovery fixture")

    @Test fun prepareEmptyBaselineAndUnknownRequest() = runBlocking {
        check(!context.getDatabasePath("hub-time.db").exists()) { "Choose a fresh hubFixtureId; an existing test database must not be overwritten" }
        val wire = proxy!!
        // A raw program probe demonstrates ACK 0 alone cannot bypass a never-read empty baseline.
        var probe = ConnectionInfo(origin, newId(), CredentialStore.secret())
        val http = HubHttp()
        val login = http.jsonRequest(probe, "/auth/login", "POST", json("access_key" to accessKey, "program" to true,
            "sync_scope" to "time", "client" to json("id" to probe.clientId, "secret" to probe.clientSecret)).toString(), login = true)
        probe = probe.copy(token = login.getString("session_token"))
        val me = http.jsonRequest(probe, "/devices/me", discovery = true)
        probe = probe.copy(generation = me.getString("sync_generation"))
        assertTrue(me.getBoolean("baseline_required"))
        http.jsonRequest(probe, "/sync/modules/time/ack", "POST", json("cursor" to 0).toString())
        val beforeRead = http.jsonRequest(probe, "/devices/me", discovery = true)
        assertTrue(beforeRead.getBoolean("baseline_required"))
        val gate = failure { http.jsonRequest(probe, "/todos", "POST", mutation(newId()).toString()) }
        assertEquals("baseline_required", (gate as HubException).code)
        val emptyPage = http.jsonRequest(probe, "/sync/modules/time/changes?after=0&limit=100")
        assertEquals(0, emptyPage.getJSONArray("changes").length())
        assertEquals(0L, emptyPage.exactLong("next_cursor")); assertEquals(0L, emptyPage.exactLong("high_watermark"))
        assertFalse(emptyPage.getBoolean("has_more"))
        http.jsonRequest(probe, "/sync/modules/time/ack", "POST", json("cursor" to 0).toString())
        assertFalse(http.jsonRequest(probe, "/devices/me", discovery = true).getBoolean("baseline_required"))
        http.jsonRequest(probe, "/auth/logout", "POST", "{}")

        val own = HubRepository(context, "time").also { repo = it }
        wire.arm("/sync/modules/time/ack", RecoveryProxy.Fault.BEFORE_FORWARD)
        failure { own.login(wire.origin, accessKey) }
        assertEquals("0", own.dao.meta("cursor"))
        assertEquals("true", own.dao.meta("ackPending"))
        assertFalse(own.state.value.baselineReady)
        val localGate = failure { own.command("/todos", "POST", mutation(newId())) }
        assertEquals("baseline_required", (localGate as HubException).code)
        assertNull(own.dao.pending())
        assertEquals(0, wire.count("/todos"))
        own.synchronize()
        assertTrue(own.state.value.baselineReady)
        assertEquals("0", own.dao.meta("cursor"))
        assertTrue(own.snapshots("todo").isEmpty())
        val old = own.state.value.contextId
        val confirmedId = newId(); own.command("/todos", "POST", mutation(confirmedId))
        own.saveDraft("before-real-restore", json("note" to "Synthetic draft must survive a real restored generation"), old)
        val unknownId = newId(); val unknown = mutation(unknownId)
        wire.arm("/todos", RecoveryProxy.Fault.TRUNCATE_SUCCESS)
        failure { own.command("/todos", "POST", unknown, old) }
        assertEquals(unknown.toString(), own.dao.pending()!!.body)
        assertEquals(1L, own.get("/todos/$unknownId").getJSONObject("todo").exactLong("version"))
        own.dao.putMeta(LocalMeta("test:oldContext", old))
        own.dao.putMeta(LocalMeta("test:confirmedId", confirmedId))
        own.dao.putMeta(LocalMeta("test:unknownId", unknownId))
        own.dao.putMeta(LocalMeta("test:pendingId", own.dao.pending()!!.id))
        own.dao.putMeta(LocalMeta("test:phase", "prepared"))
    }

    @Test fun restoredGenerationRequiresExplicitNewIdentity() = runBlocking {
        check(context.getDatabasePath("hub-time.db").exists()) { "Run prepareEmptyBaselineAndUnknownRequest first with the same hubFixtureId" }
        val wire = proxy!!
        val own = HubRepository(context, "time").also { repo = it }
        assertEquals("prepared", own.dao.meta("test:phase"))
        val old = own.dao.meta("test:oldContext")!!
        val unknownId = own.dao.meta("test:unknownId")!!
        val confirmedId = own.dao.meta("test:confirmedId")!!
        val pendingId = own.dao.meta("test:pendingId")!!
        val frozenBody = own.dao.pending()!!.body
        own.initialize()
        assertFalse("Restore must revoke the saved program session", own.state.value.connected)
        assertEquals(old, own.state.value.contextId)
        assertEquals(pendingId, own.dao.pending()!!.id)
        val ordinaryLogin = failure { own.login(wire.origin, accessKey) }
        assertEquals("client_context_unavailable", (ordinaryLogin as HubException).code)
        assertEquals(old, own.state.value.contextId)
        assertEquals(frozenBody, own.dao.pending()!!.body)
        assertNotNull(own.draft("before-real-restore"))
        assertEquals(0, wire.count("/todos"))

        own.login(wire.origin, accessKey, reattach = true)
        val current = own.state.value.contextId
        assertNotEquals(old.substringBefore(':'), current.substringBefore(':'))
        assertNotEquals(old.substringAfter(':'), current.substringAfter(':'))
        assertTrue(own.state.value.baselineReady)
        assertNull(own.dao.pending())
        assertTrue(own.requestHistory().any { it.id == pendingId && it.state == "archived" && it.body == frozenBody })
        assertTrue(own.retainedDrafts().any { it.contextId == old && it.key == "before-real-restore" })
        assertTrue(own.retainedArchives().isNotEmpty())
        val snapshots = own.snapshots("todo")
        assertEquals(1L, snapshots.single { it.getString("id") == confirmedId }.exactLong("version"))
        assertEquals(1L, snapshots.single { it.getString("id") == unknownId }.exactLong("version"))
        assertEquals("An old unknown request must not be automatically replayed across restore", 0, wire.count("/todos"))
        val stale = failure { own.command("/todos", "POST", JSONObject(frozenBody), old) }
        assertEquals("old_context", (stale as HubException).code)
        val draft = failure { own.saveDraft("late-old-result", json("fixture" to true), old) }
        assertEquals("old_context", (draft as HubException).code)
        assertEquals(0, wire.count("/todos"))
        assertEquals("no_pending_request", (failure { own.retryPending() } as HubException).code)
        val fresh = own.command("/todos", "POST", mutation(newId()))
        assertEquals(1L, fresh.getJSONObject("todo").exactLong("version"))
        own.dao.putMeta(LocalMeta("test:phase", "completed"))
        val evidence = json("fixture_id" to fixtureId, "empty_baseline_cursor" to 0,
            "old_generation" to old.substringAfter(':'), "generation" to current.substringAfter(':'),
            "restored_objects" to snapshots.size, "old_request_preserved" to true,
            "old_draft_preserved" to true, "automatic_replays" to 0, "baseline_ready" to true)
        val target = File(InstrumentationRegistry.getInstrumentation().targetContext.getExternalFilesDir(null), "generation-recovery-result.json")
        target.writeText(evidence.toString())
        InstrumentationRegistry.getInstrumentation().sendStatus(0, Bundle().apply { putString("generation_evidence", target.absolutePath) })
    }
}
