package dev.personalhub.shared

import org.json.JSONObject

/** Explicit capability boundary; older App builds must upgrade before reading the new mail model. */
internal object HubProtocol {
    const val sync = 15L
    const val module = 2L
    fun requireSync(response: JSONObject) {
        if (response.exactLong("sync_protocol") != sync) throw HubException("sync_protocol_upgrade_required")
    }
    fun requireModule(response: JSONObject) {
        if (response.exactLong("module_sync_protocol") != module) throw HubException("module_sync_protocol_upgrade_required")
    }
}
