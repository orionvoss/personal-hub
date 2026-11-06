import { validateFinance } from "/assets/finance/snapshot.js";
import { validateTodo } from "/assets/time/snapshot.js";
// Apply complete typed snapshots in sequence order. Cross-page links can still be incomplete.
// Only the caller finishing every page may mark a recovery baseline complete.
export function applyChanges(page, state, safe, fail, cursor) {
  if (!Array.isArray(page.changes) || typeof page.has_more !== "boolean") throw fail("invalid_baseline");
  let sequence = cursor;
  const staged = new Map();
  for (const change of page.changes) {
    if (!["record", "todo", "event", "series", "finance"].includes(change.entity_type))
      throw fail("sync_protocol_upgrade_required");
    const snapshot = change[change.entity_type];
    safe(change.sequence);
    safe(snapshot.version);
    if (cursor !== undefined && change.sequence !== ++sequence) throw fail("invalid_baseline");
    const key=change.entity_type+":"+snapshot.id;
    const prior=staged.get(key)||state.get(key);
    if (snapshot.version !== (prior?.version || 0)+1) throw fail("invalid_baseline_version");
    if (change.entity_type === "todo") validateTodo(snapshot, safe, fail);
    if (change.entity_type === "finance") validateFinance(snapshot);
    staged.set(key, snapshot);
  }
  if (cursor !== undefined && (page.next_cursor !== sequence || !Number.isSafeInteger(page.high_watermark) || page.high_watermark < sequence || (page.has_more && !page.changes.length) || (!page.has_more && page.high_watermark !== sequence))) throw fail("invalid_baseline");
  for(const [key,snapshot] of staged)state.set(key,snapshot);
}
export function validateLinks(state) {
  const endpoints=new Set();
  for(const snapshot of state.values())if(snapshot.kind==="account"&&!snapshot.deleted)for(const c of snapshot.data.currencies)endpoints.add(c.id);
  for (const snapshot of state.values()) {
    if(snapshot.kind==="transaction"&&!snapshot.deleted)for(const leg of [snapshot.data.from,snapshot.data.to])if(leg&&!endpoints.has(leg.endpoint))throw new Error("恢复基线的账户关联尚不完整。");
    if (snapshot.kind !== "bill_period" || snapshot.deleted) continue;
    const data=snapshot.data;
    if (state.get("finance:"+data.plan_id)?.kind !== "bill_plan") throw new Error("恢复基线的计划关联尚不完整。");
    if (data.handling.status === "confirmed" && state.get("finance:"+data.handling.transaction_id)?.kind !== "transaction") throw new Error("恢复基线的交易关联尚不完整。");
  }
}
