import { validateFinance } from "/assets/finance/snapshot.js";
import { validateTodo } from "/assets/time/snapshot.js";
// Apply complete typed snapshots in sequence order. Cross-page links can still be incomplete.
// Only the caller finishing every page may mark a recovery baseline complete.
export function applyChanges(page, state, safe, fail) {
  for (const change of page.changes) {
    if (!["record", "todo", "event", "series", "finance"].includes(change.entity_type))
      throw fail("sync_protocol_upgrade_required");
    const snapshot = change[change.entity_type];
    safe(change.sequence);
    safe(snapshot.version);
    if (change.entity_type === "todo") validateTodo(snapshot, safe, fail);
    if (change.entity_type === "finance") validateFinance(snapshot);
    state.set(change.entity_type + ":" + snapshot.id, snapshot);
  }
}
