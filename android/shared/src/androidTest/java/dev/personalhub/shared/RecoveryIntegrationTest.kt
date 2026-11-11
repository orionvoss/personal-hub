package dev.personalhub.shared

import android.content.Context
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** Real Rust + real Room + real Android Keystore. All data is synthetic and directories are new. */
@RunWith(AndroidJUnit4::class)
class RecoveryIntegrationTest {
    private lateinit var base: Context
    private lateinit var directory: File
    private lateinit var origin: String
    private lateinit var accessKey: String
    private val repositories = mutableListOf<HubRepository>()
    private val proxies = mutableListOf<RecoveryProxy>()

    @Before fun setup() {
        base = InstrumentationRegistry.getInstrumentation().targetContext
        val arguments = InstrumentationRegistry.getArguments()
        origin = arguments.getString("hubOrigin") ?: error("Supply isolated hubOrigin")
        accessKey = arguments.getString("hubAccessKey") ?: error("Supply synthetic hubAccessKey")
        require(origin.startsWith("http://127.0.0.1:")) { "Only the isolated ADB-reversed Rust fixture is allowed" }
        directory = File(base.cacheDir, "hub-recovery-${newId()}").also { check(it.mkdirs()) }
    }
    @After fun close() {
        repositories.forEach { it.db.close() }
        proxies.forEach { it.close() }
        // Leave isolated artifacts in the test sandbox for inspection; do not erase any other app data.
    }
    private fun context(name: String = newId()): IsolatedHubContext = IsolatedHubContext(base, File(directory, name))
    private fun repository(isolated: Context = context(), scope: String = "time"): HubRepository = HubRepository(isolated, scope).also(repositories::add)
    private fun proxy(): RecoveryProxy = RecoveryProxy(origin).also(proxies::add)
    private suspend fun enrolled(address: String = origin, isolated: Context = context()): HubRepository = repository(isolated).also { it.login(address, accessKey) }
    private fun todo(id: String = newId()): JSONObject = json("request_id" to newId(), "id" to id, "base_version" to 0, "title" to "Synthetic Android recovery fixture")
    private suspend fun seed(writer: HubRepository, id: String = newId()): String {
        // Seeding calls the same formal HTTP endpoint; the reader under test uses the real repository.
        writer.http.jsonRequest(writer.requireConnection(), "/todos", "POST", todo(id).toString())
        return id
    }
    private suspend fun failure(block: suspend () -> Unit): Exception {
        try { block() } catch (error: Exception) { return error }
        throw AssertionError("Expected the injected fault to interrupt the operation")
    }
    private suspend fun serverCursor(repo: HubRepository): Long = repo.get("/devices/me").exactLong("acknowledged_cursor")

    @Test fun acknowledgedReplyLossRestartsFromDurablePage() = runBlocking {
        verifyAckRestart(RecoveryProxy.Fault.TRUNCATE_SUCCESS, acknowledged = true)
    }
    @Test fun ackNeverReachedServerRestartsFromDurablePage() = runBlocking {
        verifyAckRestart(RecoveryProxy.Fault.BEFORE_FORWARD, acknowledged = false)
    }
    private suspend fun verifyAckRestart(fault: RecoveryProxy.Fault, acknowledged: Boolean) {
        val writer = enrolled(); val marker = seed(writer)
        val wire = proxy(); val ownContext = context("reader")
        val first = repository(ownContext)
        wire.arm("/sync/modules/time/ack", fault)
        failure { first.login(wire.origin, accessKey) }
        val id = first.connection!!.clientId
        val cursor = first.dao.meta("cursor")!!.toLong()
        assertTrue("A complete page must be durable before its ACK", cursor > 0)
        assertEquals("true", first.dao.meta("ackPending"))
        assertFalse(first.state.value.baselineReady)
        assertTrue(first.dao.allSnapshots().isNotEmpty())
        assertEquals(if (acknowledged) cursor else 0L, serverCursor(first))
        first.db.close()
        val restored = repository(ownContext)
        restored.initialize()
        assertTrue(restored.state.value.baselineReady)
        assertEquals(id, restored.connection!!.clientId)
        assertEquals("false", restored.dao.meta("ackPending"))
        assertEquals(restored.dao.meta("cursor")!!.toLong(), serverCursor(restored))
        assertEquals(1, restored.snapshots("todo").count { it.getString("id") == marker })
        val attempts = wire.traces.filter { it.path == "/sync/modules/time/ack" && JSONObject(it.body).exactLong("cursor") == cursor }
        assertTrue("Restart must ACK the original durable boundary", attempts.size >= 2)
    }

    @Test fun sqlitePageFailureRollsBackSnapshotsCursorAndNeverAcknowledges() = runBlocking {
        val writer = enrolled(); val wire = proxy(); val reader = enrolled(wire.origin)
        val cursor = reader.dao.meta("cursor")!!
        val ackCount = wire.count("/sync/modules/time/ack")
        val marker = seed(writer)
        reader.db.openHelper.writableDatabase.execSQL("CREATE TRIGGER synthetic_page_failure BEFORE INSERT ON snapshots BEGIN SELECT RAISE(ABORT, 'synthetic storage fault'); END")
        try {
            failure { reader.synchronize() }
            assertEquals(cursor, reader.dao.meta("cursor"))
            assertNull(reader.dao.snapshot("todo", marker))
            assertEquals("No ACK may follow a failed Room page transaction", ackCount, wire.count("/sync/modules/time/ack"))
            assertEquals(cursor.toLong(), serverCursor(reader))
        } finally { reader.db.openHelper.writableDatabase.execSQL("DROP TRIGGER synthetic_page_failure") }
        reader.synchronize()
        assertTrue(reader.state.value.baselineReady)
        assertEquals(1L, reader.dao.snapshot("todo", marker)!!.version)
        assertTrue(reader.dao.meta("cursor")!!.toLong() > cursor.toLong())
        assertEquals(reader.dao.meta("cursor")!!.toLong(), serverCursor(reader))
    }

    @Test fun successfulWriteWithLostJsonRetainsOriginalIdentityAndRequestAcrossReLogin() = runBlocking {
        val wire = proxy(); val ownContext = context("writer")
        val first = enrolled(wire.origin, ownContext)
        val originalId = first.connection!!.clientId
        val originalSecret = first.connection!!.clientSecret
        val originalContext = first.state.value.contextId
        first.saveDraft("fixture-draft", json("note" to "Retain this synthetic draft"))
        val body = todo(); val objectId = body.getString("id")
        wire.arm("/todos", RecoveryProxy.Fault.TRUNCATE_SUCCESS)
        failure { first.command("/todos", "POST", body) }
        val pending = first.dao.pending()!!
        assertEquals(body.toString(), pending.body)
        assertTrue(first.state.value.pending)
        val firstReceipt = wire.traces.last { it.path == "/todos" }.sequence!!
        first.db.close()
        val restored = repository(ownContext); restored.initialize()
        assertEquals(body.toString(), restored.dao.pending()!!.body)
        assertEquals(1L, restored.dao.snapshot("todo", objectId)!!.version)
        // Revoke only this synthetic program session without editing its persisted installation identity.
        restored.http.jsonRequest(restored.requireConnection(), "/auth/logout", "POST", "{}")
        val expired = failure { restored.synchronize() }
        assertEquals("unauthorized", (expired as HubException).code)
        restored.login(wire.origin, accessKey)
        assertEquals(originalId, restored.connection!!.clientId)
        assertTrue("The recovery proof must remain the same", originalSecret == restored.connection!!.clientSecret)
        assertEquals(originalContext, restored.state.value.contextId)
        val result = restored.retryPending()
        assertEquals(firstReceipt, result.exactLong("sequence"))
        assertNull(restored.dao.pending())
        assertEquals(1L, result.getJSONObject("todo").exactLong("version"))
        assertEquals(1, restored.snapshots("todo").count { it.getString("id") == objectId })
        assertNotNull(restored.draft("fixture-draft"))
        val writes = wire.traces.filter { it.path == "/todos" }
        assertEquals(2, writes.size)
        assertTrue("An unknown write must use exactly the same serialized body", writes.all { it.body == body.toString() })
        restored.clearQueryCache(); restored.logout()
        assertEquals(1, restored.retainedDrafts().count { it.key == "fixture-draft" })
        assertTrue(restored.requestHistory().any { it.id == pending.id && it.state == "confirmed" })
    }

    @Test fun syntacticallyValidButIncompleteSuccessRemainsUnknown() = runBlocking {
        val wire = proxy(); val repo = enrolled(wire.origin)
        val body = todo()
        wire.arm("/todos", RecoveryProxy.Fault.EMPTY_SUCCESS)
        val error = failure { repo.command("/todos", "POST", body) }
        assertEquals("invalid_write_receipt", (error as HubException).code)
        assertEquals(body.toString(), repo.dao.pending()!!.body)
        val receipt = repo.retryPending()
        assertEquals(1L, receipt.getJSONObject("todo").exactLong("version"))
        assertNull(repo.dao.pending())
    }

    @Test fun recoveryGateOnRetryCannotDeclareEarlierUnknownWriteRejected() = runBlocking {
        val wire = proxy(); val repo = enrolled(wire.origin); val body = todo()
        wire.arm("/todos", RecoveryProxy.Fault.EMPTY_SUCCESS)
        failure { repo.command("/todos", "POST", body) }
        val original = repo.dao.pending()!!
        val receiptSequence = wire.traces.last { it.path == "/todos" }.sequence!!
        // These are injected pre-dispatch gate responses; the original mutation really ran in Rust.
        val gates = listOf("sync_protocol_upgrade_required", "module_sync_protocol_upgrade_required",
            "sync_generation_mismatch", "client_context_unavailable", "baseline_required", "conflict_generation_mismatch")
        for (gate in gates) {
            wire.gate("/todos", gate)
            val error = failure { repo.retryPending() }
            assertEquals(gate, (error as HubException).code)
            assertEquals("A recovery gate cannot settle an earlier unknown outcome", original.id, repo.dao.pending()!!.id)
            assertEquals(original.body, repo.dao.pending()!!.body)
            assertTrue(repo.state.value.pending)
            // The fixture itself has not changed generations; this removes the synthetic gate state.
            repo.synchronize()
        }
        val receipt = repo.retryPending()
        assertEquals(receiptSequence, receipt.exactLong("sequence"))
        assertEquals(1L, receipt.getJSONObject("todo").exactLong("version"))
        assertNull(repo.dao.pending())
    }

    @Test fun moduleScopeRejectsCrossDomainAndLegacySyncWithoutChangingIdentity() = runBlocking {
        val repo = enrolled(); val id = repo.state.value.contextId; val cursor = repo.dao.meta("cursor")
        val cross = failure { repo.get("/finance/accounts") }
        assertEquals("sync_scope_mismatch", (cross as HubException).code)
        val legacy = failure { repo.get("/sync/changes?after=0") }
        assertEquals("module_sync_required", (legacy as HubException).code)
        assertEquals(id, repo.state.value.contextId); assertEquals(cursor, repo.dao.meta("cursor"))
        assertTrue(repo.dao.allSnapshots().all { SyncRules.allowed("time", it.entityType) })
    }

    @Test fun protocolMismatchClosesDurableGateWithoutLosingUnknownOrDraft() = runBlocking {
        val scenarios = listOf(
            Triple("/devices/me", RecoveryProxy.Fault.LEGACY_SYNC, "sync_protocol_upgrade_required"),
            Triple("/devices/me", RecoveryProxy.Fault.LEGACY_MODULE, "module_sync_protocol_upgrade_required"),
            Triple("/sync/modules/time/changes", RecoveryProxy.Fault.LEGACY_MODULE, "module_sync_protocol_upgrade_required"))
        for ((path, fault, expected) in scenarios) {
            val wire = proxy(); val ownContext = context(); val first = enrolled(wire.origin, ownContext)
            val identity = first.connection!!.clientId
            first.saveDraft("retained-protocol-draft", json("note" to "Synthetic protocol recovery"))
            wire.arm("/todos", RecoveryProxy.Fault.EMPTY_SUCCESS)
            failure { first.command("/todos", "POST", todo()) }
            val frozen = first.dao.pending()!!
            val count = wire.count("/todos")
            wire.arm(path, fault)
            assertEquals(expected, (failure { first.synchronize() } as HubException).code)
            assertFalse(first.state.value.baselineReady)
            assertEquals("false", first.dao.meta("baselineReady"))
            first.db.close()
            val restored = repository(ownContext)
            assertEquals(1, restored.retainedDrafts().count { it.key == "retained-protocol-draft" })
            assertEquals(identity, restored.connection!!.clientId)
            assertFalse("Restart must not resurrect the cached write gate", restored.state.value.baselineReady)
            assertEquals(frozen.id, restored.dao.pending()!!.id)
            assertEquals(frozen.body, restored.dao.pending()!!.body)
            assertEquals("baseline_required", (failure { restored.retryPending() } as HubException).code)
            assertEquals("A closed gate must not send the frozen request", count, wire.count("/todos"))
            restored.synchronize()
            assertTrue(restored.state.value.baselineReady)
            restored.retryPending()
            assertNull(restored.dao.pending())
            assertEquals(count + 1, wire.count("/todos"))
            assertTrue(wire.traces.filter { it.path == "/todos" }.all { it.body == frozen.body })
        }
    }

    @Test fun logoutAndCacheCleanupPreserveUnknownRequestAndDraft() = runBlocking {
        val wire = proxy(); val repo = enrolled(wire.origin)
        val identity = repo.connection!!.clientId
        repo.saveDraft("still-pending", json("note" to "Synthetic pending work"))
        val body = todo()
        wire.arm("/todos", RecoveryProxy.Fault.EMPTY_SUCCESS)
        failure { repo.command("/todos", "POST", body) }
        val frozen = repo.dao.pending()!!
        repo.clearQueryCache(); repo.logout()
        assertEquals(frozen.id, repo.dao.pending()!!.id)
        assertEquals(frozen.body, repo.dao.pending()!!.body)
        assertEquals(1, repo.retainedDrafts().count { it.key == "still-pending" })
        assertFalse(repo.state.value.connected)
        repo.login(wire.origin, accessKey)
        assertEquals(identity, repo.connection!!.clientId)
        repo.retryPending()
        assertNull(repo.dao.pending())
        assertTrue(repo.requestHistory().any { it.id == frozen.id && it.state == "confirmed" })
    }

    @Test fun delayedOldContextCannotSaveOrReplayAfterExplicitReattachment() = runBlocking {
        val wire = proxy(); val repo = enrolled(wire.origin)
        val old = repo.state.value.contextId
        repo.saveDraft("old-generation-draft", json("note" to "Preserve this synthetic candidate"), old)
        wire.arm("/todos", RecoveryProxy.Fault.TRUNCATE_SUCCESS)
        failure { repo.command("/todos", "POST", todo(), old) }
        val pendingId = repo.dao.pending()!!.id
        repo.login(wire.origin, accessKey, reattach = true)
        assertNotEquals(old, repo.state.value.contextId)
        assertNull(repo.dao.pending())
        assertTrue(repo.requestHistory().any { it.id == pendingId && it.state == "archived" })
        assertTrue(repo.retainedDrafts().any { it.contextId == old && it.key == "old-generation-draft" })
        assertTrue(repo.retainedArchives().isNotEmpty())
        val count = wire.count("/todos")
        val lateDraft = failure { repo.saveDraft("late-cipher", json("fixture" to true), old) }
        assertEquals("old_context", (lateDraft as HubException).code)
        val lateWrite = failure { repo.command("/todos", "POST", todo(), old) }
        assertEquals("old_context", (lateWrite as HubException).code)
        assertEquals("Old-context rejection must happen before any network write", count, wire.count("/todos"))
        assertNull(repo.draft("late-cipher"))
        assertNull(repo.dao.pending())
    }

    @Test fun failedReattachmentTransactionKeepsOldIdentityAndReusesFrozenEnrollment() = runBlocking {
        val wire = proxy(); val repo = enrolled(wire.origin)
        val oldContext = repo.state.value.contextId
        val oldCredentials = repo.dao.meta("credentials")
        val oldCursor = repo.dao.meta("cursor")
        val oldCount = repo.dao.allSnapshots().size
        repo.saveDraft("reattach-failure-draft", json("note" to "Synthetic retained candidate"))
        wire.arm("/todos", RecoveryProxy.Fault.EMPTY_SUCCESS)
        failure { repo.command("/todos", "POST", todo()) }
        val pending = repo.dao.pending()!!
        repo.db.openHelper.writableDatabase.execSQL("CREATE TRIGGER synthetic_reattach_failure BEFORE INSERT ON metadata WHEN NEW.key='credentials' BEGIN SELECT RAISE(ABORT, 'synthetic reattachment storage fault'); END")
        try {
            failure { repo.login(wire.origin, accessKey, reattach = true) }
            assertEquals(oldContext, repo.state.value.contextId)
            assertEquals(oldContext, repo.connection!!.contextId)
            assertTrue("Encrypted active credentials must be unchanged", oldCredentials == repo.dao.meta("credentials"))
            assertEquals(oldCursor, repo.dao.meta("cursor"))
            assertEquals(oldCount, repo.dao.allSnapshots().size)
            assertEquals(pending.id, repo.dao.pending()!!.id)
            assertTrue(repo.retainedArchives().isEmpty())
            assertNotNull(repo.draft("reattach-failure-draft"))
        } finally { repo.db.openHelper.writableDatabase.execSQL("DROP TRIGGER synthetic_reattach_failure") }
        val enrollment = ConnectionInfo.parse(JSONObject(CredentialStore().open(repo.dao.meta("enrollment")!!))).clientId
        repo.login(wire.origin, accessKey, reattach = true)
        assertEquals(enrollment, repo.connection!!.clientId)
        assertNotEquals(oldContext, repo.state.value.contextId)
        assertNull(repo.dao.meta("enrollment"))
        assertTrue(repo.requestHistory().any { it.id == pending.id && it.state == "archived" })
        assertTrue(repo.retainedDrafts().any { it.contextId == oldContext && it.key == "reattach-failure-draft" })
    }

    @Test fun completeBaselineConsumesEveryDeliveredPage() = runBlocking {
        val writer = enrolled()
        val ids = (0 until 103).map { seed(writer) }.toSet()
        val wire = proxy(); val reader = enrolled(wire.origin)
        val pages = wire.traces.filter { it.path.startsWith("/sync/modules/time/changes?") }
        assertTrue("The fixture must cross the server's 100-change page size", pages.size >= 2)
        assertTrue(pages.any { it.hasMore == true })
        assertEquals(ids, reader.snapshots("todo").map { it.getString("id") }.filter { it in ids }.toSet())
        assertTrue(reader.state.value.baselineReady)
        assertEquals(reader.dao.meta("cursor")!!.toLong(), serverCursor(reader))
    }
}
