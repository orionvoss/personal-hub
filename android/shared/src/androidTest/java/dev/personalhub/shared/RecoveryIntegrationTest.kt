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
    @Test fun sqlitePageFailureRollsBackSnapshotsCursor() = runBlocking {
        val writer = enrolled(); val wire = proxy(); val reader = enrolled(wire.origin)
        val cursor = reader.dao.meta("cursor")!!
        val marker = seed(writer)
        reader.db.openHelper.writableDatabase.execSQL("CREATE TRIGGER synthetic_page_failure BEFORE INSERT ON snapshots BEGIN SELECT RAISE(ABORT, 'synthetic storage fault'); END")
        try {
            failure { reader.synchronize() }
            assertEquals(cursor, reader.dao.meta("cursor"))
            assertNull(reader.dao.snapshot("todo", marker))
        } finally { reader.db.openHelper.writableDatabase.execSQL("DROP TRIGGER synthetic_page_failure") }
        reader.synchronize()
        assertTrue(reader.state.value.baselineReady)
        assertEquals(1L, reader.dao.snapshot("todo", marker)!!.version)
        assertTrue(reader.dao.meta("cursor")!!.toLong() > cursor.toLong())
    }

    @Test fun successfulWriteWithLostJsonRetainsOriginalIdentityAndRequestAcrossReLogin() = runBlocking {
        val wire = proxy(); val ownContext = context("writer")
        val first = enrolled(wire.origin, ownContext)
        val originalId = first.connection!!.clientId
        val originalContext = first.state.value.contextId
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
        assertEquals(originalContext, restored.state.value.contextId)
        val result = restored.retryPending()
        assertEquals(firstReceipt, result.exactLong("sequence"))
        assertNull(restored.dao.pending())
        assertEquals(1L, result.getJSONObject("todo").exactLong("version"))
        assertEquals(1, restored.snapshots("todo").count { it.getString("id") == objectId })
        val writes = wire.traces.filter { it.path == "/todos" }
        assertEquals(2, writes.size)
        assertTrue("An unknown write must use exactly the same serialized body", writes.all { it.body == body.toString() })
        restored.clearQueryCache(); restored.logout()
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
            "sync_generation_mismatch", "client_context_unavailable", "conflict_generation_mismatch")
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

    @Test fun protocolMismatchClosesDurableGateWithoutLosingUnknown() = runBlocking {
        val scenarios = listOf(
            Triple("/devices/me", RecoveryProxy.Fault.LEGACY_SYNC, "sync_protocol_upgrade_required"),
            Triple("/devices/me", RecoveryProxy.Fault.LEGACY_MODULE, "module_sync_protocol_upgrade_required"),
            Triple("/sync/modules/time/changes", RecoveryProxy.Fault.LEGACY_MODULE, "module_sync_protocol_upgrade_required"))
        for ((path, fault, expected) in scenarios) {
            val wire = proxy(); val ownContext = context(); val first = enrolled(wire.origin, ownContext)
            val identity = first.connection!!.clientId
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
            assertEquals(identity, restored.connection!!.clientId)
            assertFalse("Restart must not resurrect the cached write gate", restored.state.value.baselineReady)
            assertEquals(frozen.id, restored.dao.pending()!!.id)
            assertEquals(frozen.body, restored.dao.pending()!!.body)
            restored.synchronize()
            assertTrue(restored.state.value.baselineReady)
            restored.retryPending()
            assertNull(restored.dao.pending())
            assertEquals(count + 1, wire.count("/todos"))
            assertTrue(wire.traces.filter { it.path == "/todos" }.all { it.body == frozen.body })
        }
    }

    @Test fun logoutAndCacheCleanupPreserveUnknownRequest() = runBlocking {
        val wire = proxy(); val repo = enrolled(wire.origin)
        val identity = repo.connection!!.clientId
        val body = todo()
        wire.arm("/todos", RecoveryProxy.Fault.EMPTY_SUCCESS)
        failure { repo.command("/todos", "POST", body) }
        val frozen = repo.dao.pending()!!
        repo.clearQueryCache(); repo.logout()
        assertEquals(frozen.id, repo.dao.pending()!!.id)
        assertEquals(frozen.body, repo.dao.pending()!!.body)
        assertFalse(repo.state.value.connected)
        repo.login(wire.origin, accessKey)
        assertEquals(identity, repo.connection!!.clientId)
        repo.retryPending()
        assertNull(repo.dao.pending())
        assertTrue(repo.requestHistory().any { it.id == frozen.id && it.state == "confirmed" })
    }

    @Test fun reloginKeepsUnknownRequestAndRejectsStaleEdits() = runBlocking {
        val wire = proxy(); val repo = enrolled(wire.origin)
        val old = repo.state.value.contextId
        wire.arm("/todos", RecoveryProxy.Fault.TRUNCATE_SUCCESS)
        failure { repo.command("/todos", "POST", todo(), old) }
        val pending = repo.dao.pending()!!
        repo.login(wire.origin, accessKey)
        assertEquals(old, repo.state.value.contextId)
        assertEquals(pending.id, repo.dao.pending()!!.id)
        val count = wire.count("/todos")
        val stale = failure { repo.command("/todos", "POST", todo(), "stale") }
        assertEquals("old_context", (stale as HubException).code)
        assertEquals(count, wire.count("/todos"))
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
    }
}
