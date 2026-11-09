import { validateFinance } from "/assets/finance/snapshot.js";
import { validateTodo } from "/assets/time/snapshot.js";
// Apply complete typed snapshots in sequence order. Cross-page links can still be incomplete.
// Only the caller finishing every page may mark a recovery baseline complete.
export function applyChanges(page, state, safe, fail, cursor) {
  if (!Array.isArray(page.changes) || typeof page.has_more !== "boolean") throw fail("invalid_baseline");
  let sequence = cursor;
  const staged = new Map();
  for (const change of page.changes) {
    if (!["record", "todo", "event", "series", "finance"].includes(change?.entity_type))
      throw fail("sync_protocol_upgrade_required");
    const snapshot = change[change.entity_type];
    if (typeof snapshot?.id !== "string" || !/^[\w-]{1,64}$/.test(snapshot.id)
        || typeof snapshot.deleted !== "boolean") throw fail("invalid_baseline");
    safe(change.sequence);
    safe(snapshot.version);
    if (cursor !== undefined && change.sequence !== ++sequence) throw fail("invalid_baseline");
    const key=change.entity_type+":"+snapshot.id;
    const prior=staged.get(key)||state.get(key);
    if (snapshot.version !== (prior?.version || 0)+1) throw fail("invalid_baseline_version");
    switch (change.entity_type) {
      case "todo":
        validateTodo(snapshot, safe, fail);
        break;
      case "finance":
        validateFinance(snapshot);
        break;
      case "record":
        if (snapshot.deleted ? snapshot.content !== null : typeof snapshot.content !== "string")
          throw fail("invalid_baseline");
        break;
      default: // Event and series snapshots both carry complete data or a tombstone.
        if (snapshot.deleted ? snapshot.data !== null : !snapshot.data || typeof snapshot.data !== "object" || Array.isArray(snapshot.data))
          throw fail("invalid_baseline");
    }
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

async function device(io, own, safe, failure) {
  const me = await io.api("/devices/me", "GET", undefined, own, true);
  if (me.sync_protocol !== 8) throw failure("sync_protocol_upgrade_required");
  if (me.device_id !== own.clientId || typeof me.sync_generation !== "string"
      || !/^[0-9a-f]{64}$/.test(me.sync_generation)
      || typeof me.baseline_required !== "boolean") throw failure("invalid_device_response");
  if (own.generation && own.generation !== me.sync_generation) throw failure("sync_generation_mismatch");
  safe(me.acknowledged_cursor);
  if (me.acknowledged_cursor > own.cursor) {
    throw new Error("服务端进度领先本地状态。请恢复原状态或明确重新接入。");
  }
  return me;
}

export async function activateSync(io, access, saved, safe, failure) {
  const own = {
    clientId: saved.client.id,
    generation: saved.generation,
    cursor: saved.cursor,
    baseline: true,
    controller: new AbortController(),
    state: new Map(saved.snapshots),
  };
  io.session = own;
  const me = await device(io, own, safe, failure);
  own.generation = me.sync_generation;
  own.baseline = me.baseline_required || me.acknowledged_cursor < own.cursor || saved.baselinePending === true;
  if (!own.baseline && saved.baselinePending === undefined) {
    try {
      validateLinks(own.state);
    } catch (_) {
      // Older saved contexts lack a page completion marker. Check their links.
      own.baseline = true;
    }
  }
  await access.save({ generation: own.generation }, own.clientId);
  if (own !== io.session) throw failure("cancelled");
  return own;
}

export async function rebuildBaseline(io, access, own, safe, failure) {
  async function ack() {
    const result = await io.api("/sync/ack", "POST", { cursor: own.cursor }, own);
    if (result.acknowledged_cursor !== own.cursor) throw failure("invalid_baseline_ack");
  }
  const me = await device(io, own, safe, failure);
  // A previous attempt may have committed the page to IndexedDB but lost the ACK.
  if (me.acknowledged_cursor < own.cursor) await ack();
  while (true) {
    const page = await io.api("/sync/changes?after=" + own.cursor + "&limit=200", "GET", undefined, own);
    const saved = await access.load();
    try {
      applyChanges(page, own.state, safe, failure, own.cursor);
      if (!page.has_more) validateLinks(own.state);
      await access.save({
        cursor: page.next_cursor,
        snapshots: [...own.state],
        baselinePending: page.has_more,
      }, own.clientId);
    } catch (error) {
      own.state = new Map(saved.snapshots);
      throw error;
    }
    own.cursor = page.next_cursor;
    await ack();
    if (!page.has_more) break;
  }
  const after = await device(io, own, safe, failure);
  if (after.baseline_required || after.acknowledged_cursor !== own.cursor) throw failure("baseline_required");
  own.baseline = false;
}
