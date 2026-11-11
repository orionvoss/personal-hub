package dev.personalhub.shared

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class ModuleContractTest {
    private fun todo(id: String, version: Long = 1) = json("id" to id, "version" to version, "deleted" to false, "title" to "任务", "completed" to false)
    private fun page(next: Long, high: Long = next, vararg changes: JSONObject) = json(
        "sync_scope" to "time", "module_sync_protocol" to HubProtocol.module, "next_cursor" to next,
        "high_watermark" to high, "has_more" to (next < high), "changes" to JSONArray(changes.toList()))
    private fun change(sequence: Long, snapshot: JSONObject) = json("sequence" to sequence, "entity_type" to "todo", "todo" to snapshot)
    @Test fun moduleGapsAndOtherModuleTailUseReturnedCursor() {
        val p = page(41, 41, change(7, todo("a")), change(19, todo("b")))
        val staged = SyncRules.page("time", p, 0, emptyMap())
        assertEquals(setOf("todo:a","todo:b"), staged.keys)
        assertEquals(41L, p.exactLong("next_cursor"))
    }
    @Test fun emptyPageCanAdvanceAndEmptyInitialBaselineIsValid() {
        assertTrue(SyncRules.page("time", page(90), 41, emptyMap()).isEmpty())
        assertTrue(SyncRules.page("time", page(0), 0, emptyMap()).isEmpty())
    }
    @Test fun versionsAndCursorRemainExactBeyondJavaScriptSafeInteger() {
        val cursor = 9_007_199_254_740_993L
        val p = JSONObject(page(cursor + 2, cursor + 2, change(cursor + 1, todo("a", cursor + 1))).toString())
        val staged = SyncRules.page("time", p, cursor, mapOf("todo:a" to todo("a", cursor)))
        assertEquals(cursor + 1, staged.getValue("todo:a").exactLong("version"))
        assertEquals(cursor + 2, p.exactLong("next_cursor"))
    }
    @Test fun rejectsVersionGapAndCrossModuleWithoutMutatingPrior() {
        val prior = mapOf("todo:a" to todo("a"))
        assertThrows(Exception::class.java) { SyncRules.page("time", page(3, 3, change(3, todo("a", 3))), 1, prior) }
        assertEquals(1, prior.getValue("todo:a").exactLong("version"))
        val cross = json("sequence" to 2, "entity_type" to "finance", "finance" to json())
        assertThrows(Exception::class.java) { SyncRules.page("time", page(2, 2, cross), 1, prior) }
    }
    @Test fun repeatedEntityWithinPageUsesStagedVersion() {
        val result = SyncRules.page("time", page(8,8,change(3,todo("a")),change(8,todo("a",2))),0,emptyMap())
        assertEquals(2L,result.getValue("todo:a").exactLong("version"))
    }
    @Test fun danglingTaskRelationshipDoesNotCompleteBaseline() {
        val task = todo("a").put("relations",json("parent_id" to null,"primary_project_id" to "missing","project_ids" to JSONArray()))
        assertThrows(Exception::class.java) { SyncRules.links("time", mapOf("todo:a" to task)) }
    }
    @Test fun malformedFloatCursorNeverRoundsIntoAnAck() {
        val p = page(2).put("next_cursor", 2.0)
        assertThrows(Exception::class.java) { SyncRules.page("time", p, 0, emptyMap()) }
    }
    @Test fun olderModuleContractIsRejectedBeforeAnyPageIsStaged() {
        val old = page(1, 1, change(1, todo("a"))).put("module_sync_protocol", 1)
        assertThrows(Exception::class.java) { SyncRules.page("time", old, 0, emptyMap()) }
    }
    @Test fun badFinancialMoneyNeverBecomesACompleteReplica() {
        val row = json("id" to "t","version" to 1,"deleted" to false,"kind" to "transaction",
            "data" to json("type" to "transaction","from" to json("endpoint" to "e","amount" to 0.1)))
        assertThrows(Exception::class.java) { SyncRules.validate("finance", row) }
        row.getJSONObject("data").getJSONObject("from").put("amount","0.00000001")
        SyncRules.validate("finance",row)
    }
    @Test fun invalidReceiptCannotClearFrozenRequest() {
        val request = FrozenRequest("journal","install","generation","/todos","POST",
            json("request_id" to "request","id" to "a","base_version" to 0,"title" to "任务").toString())
        assertFalse(ReceiptRules.valid(request,json("sequence" to 1)))
        assertFalse(ReceiptRules.valid(request,json("sequence" to 1,"todo" to todo("wrong"))))
        assertTrue(ReceiptRules.valid(request,json("sequence" to 1,"todo" to todo("a"))))
    }
}
