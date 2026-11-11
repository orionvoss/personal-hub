package dev.personalhub.shared

import org.json.JSONObject

internal suspend fun HubRepository.sendFrozenUnsafe(row: FrozenRequest): JSONObject {
    val own = requireConnection()
    if (row.clientId != own.clientId || row.generation != own.generation) throw HubException("old_context")
    val result: JSONObject
    try {
        result = http.jsonRequest(own, row.path, row.method, row.body)
        if (!ReceiptRules.valid(row, result)) throw HubException("invalid_write_receipt")
    } catch (error: HubException) {
        // Only structured definitive rejections release the slot. All ambiguous outcomes remain frozen.
        val recoveryGate = error.code.startsWith("sync_") || error.code.startsWith("module_sync_") ||
            error.code in setOf("baseline_required", "client_context_unavailable", "conflict_generation_mismatch")
        if (!recoveryGate && error.status in 400..499 && error.status !in setOf(401,408,429) && error.detail?.optString("error")?.isNotBlank() == true) {
            dao.updateRequest(row.copy(state = "rejected", result = error.detail.toString()))
            publish { it.copy(pending = false) }
        }
        throw error
    }
    dao.updateRequest(row.copy(state = "confirmed", result = result.toString()))
    publish { it.copy(pending = false, status = "已保存到服务器", revision = it.revision + 1) }
    try { synchronizeUnsafe() } catch (_: Exception) {
        publish { it.copy(status = "已保存到服务器；本机副本等待同步", offline = true) }
    }
    return result
}
