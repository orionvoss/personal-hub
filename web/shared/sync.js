import { validateFinance } from "/assets/finance/snapshot.js";
import { validateTodo, validateProject, validateTodoSeries } from "/assets/time/snapshot.js";
import { validateMail, validateMailLinks } from "/assets/mail/snapshot.js";
import { validateMaterial, validateMaterialLinks } from "/assets/material/snapshot.js";
import { validateVault } from "/assets/vault/snapshot.js";
import { isNetworkFailure, offlineChanged } from "/assets/shared/offline.js";
// Apply complete typed snapshots in sequence order. Cross-page links can still be incomplete.
// Only the caller finishing every page may mark a recovery baseline complete.
export function applyChanges(page, state, safe, fail, cursor) {
  if (!Array.isArray(page.changes) || typeof page.has_more !== "boolean") throw fail("invalid_baseline");
  let sequence = cursor;
  const staged = new Map();
  for (const change of page.changes) {
    if (!["record", "todo", "event", "series", "finance", "project", "todo_series", "vault", "mail", "material"].includes(change?.entity_type))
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
      case "material":
        validateMaterial(snapshot, safe, fail);
        break;
      case "mail":
        validateMail(snapshot, safe, fail);
        break;
      case "vault":
        validateVault(snapshot, safe, fail);
        break;
      case "todo":
        validateTodo(snapshot, safe, fail);
        break;
      case "project":
        validateProject(snapshot, safe, fail);
        break;
      case "todo_series":
        validateTodoSeries(snapshot, safe, fail);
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
  validateMailLinks(state);
  validateMaterialLinks(state);
  const header = state.get("vault:vault-header");
  for (const [key,snapshot] of state) if (key.startsWith("vault:") && snapshot.kind === "item") {
    if (!header || header.kind !== "header" || header.deleted || (!snapshot.deleted &&
      (snapshot.data.vault_id !== header.data.vault_id || snapshot.data.key_id !== header.data.key_id)))
      throw new Error("密码库密文基线与加密头不一致。");
  }
  const active = (kind,id) => { const s=state.get(kind+":"+id);if(!s || s.deleted)throw new Error("恢复基线的项目／子任务关系不完整。");return s; };
  for (const [key,s] of state) {
    if (key.startsWith("todo:") && s.source) {
      const series=state.get("todo_series:"+s.source.series_id);
      if(!series || series.version < s.source.series_version) throw new Error("恢复基线的重复待办来源不完整。");
    }
    if (s.deleted) continue;
    const kind=key.split(":")[0];
    if (kind === "todo_series") {
      const r=s.data.relations;
      for(const id of [r?.primary_project_id,...(r?.project_ids||[])].filter(Boolean))active("project",id);
      if(r?.parent_id)active("todo",r.parent_id);
      continue;
    }
    if(kind!=="todo" && kind!=="project")continue;
    if(kind==="todo")for(const id of [s.relations?.primary_project_id,...(s.relations?.project_ids||[])].filter(Boolean))active("project",id);
    const seen=new Set([s.id]); let parent=kind==="todo"?s.relations?.parent_id:s.data.parent_id;
    while(parent){
      if(seen.has(parent))throw new Error("恢复基线含循环层次。");seen.add(parent);
      const p=active(kind,parent);parent=kind==="todo"?p.relations?.parent_id:p.data.parent_id;
    }
  }

  const endpoints=new Set();
  for(const [key,snapshot] of state)if(key.startsWith("finance:")&&snapshot.kind==="account"&&!snapshot.deleted)for(const c of snapshot.data.currencies)endpoints.add(c.id);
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
  if (me.sync_protocol !== 15) throw failure("sync_protocol_upgrade_required");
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
  const previous = io.session;
  const previousSync = io.sync;
  const own = {
    clientId: saved.client.id,
    generation: saved.generation,
    cursor: saved.cursor,
    baseline: true,
    controller: new AbortController(),
    state: new Map(saved.snapshots),
    offline: !!saved.offline,
    syncIncomplete: saved.baselinePending !== false,
    cachedAt: saved.syncedAt || null,
    cacheAsOf: saved.syncedAt || null,
  };
  io.session = own;
  io.sync = async () => {
    if (own !== io.session || own.offline) return;
    try { await rebuildBaseline(io, access, own, safe, failure); }
    catch (error) {
      if (isNetworkFailure(error) && own === io.session) offlineChanged(own, true);
      throw error;
    }
  };
  if (own.offline) { offlineChanged(own, true); previous?.controller.abort(); return own; }
  try {
    const me = await device(io, own, safe, failure);
    own.generation = me.sync_generation;
    await access.save({ generation: own.generation }, own.clientId);
    await rebuildBaseline(io, access, own, safe, failure);
    if (own !== io.session) throw failure("cancelled");
    previous?.controller.abort(); offlineChanged(own, false); return own;
  } catch (error) {
    if (error.status === 401 || ["sync_generation_mismatch", "sync_protocol_upgrade_required"].includes(error.code))
      await access.invalidateLocal(error.code);
    if (isNetworkFailure(error) && own === io.session) {
      if (saved.requireOnline) { io.session = previous; io.sync = previousSync; own.controller.abort(); throw error; }
      const retained = await access.load();
      if (retained.localAccess !== false && retained.client?.id === own.clientId && /^[0-9a-f]{64}$/.test(retained.generation)) {
        own.generation = retained.generation; own.cursor = retained.cursor;
        own.state = new Map(retained.snapshots); own.syncIncomplete = retained.baselinePending !== false;
        offlineChanged(own, true); previous?.controller.abort(); return own;
      }
    }
    throw error;
  }
}

export function rebuildBaseline(io, access, own, safe, failure) {
  if (own !== io.session) return Promise.reject(failure("cancelled"));
  if (own.offline) return Promise.resolve();
  if (own.syncPromise) return own.syncPromise;
  own.syncing = true;
  io.lock();
  own.syncPromise = pullBaseline(io, access, own, safe, failure).catch(async (error) => {
    if (error.status === 401 || ["sync_generation_mismatch", "sync_protocol_upgrade_required"].includes(error.code)) {
      io.beforeLogout?.();
      try { await access.invalidateLocal(error.code); }
      finally { if (own === io.session) io.disconnect(); }
    }
    throw error;
  }).finally(() => {
    own.syncPromise = null; own.syncing = false;
    if (own === io.session) io.lock();
  });
  return own.syncPromise;
}

async function pullBaseline(io, access, own, safe, failure) {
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
      io.snapshotsChanged?.(own);
      if (!page.has_more) validateLinks(own.state);
      const alreadyConfirmed = own.baseline === false && own.syncIncomplete === false
        && saved.baselinePending === false && saved.localAccess === true && saved.invalidReason === null
        && saved.client?.id === own.clientId && saved.generation === own.generation
        && saved.cursor === own.cursor && saved.pending === null && io.pending === null
        && !me.baseline_required && me.acknowledged_cursor === own.cursor;
      if (alreadyConfirmed && !page.has_more && !page.changes.length && page.next_cursor === own.cursor) {
        // A live server confirmation proves this unchanged cursor was already acknowledged.
        // Keep the final identity/baseline check, but do not rewrite every snapshot for a timestamp.
        const after = await device(io, own, safe, failure);
        if (after.baseline_required || after.acknowledged_cursor !== own.cursor) throw failure("baseline_required");
        return;
      }
      await access.save({
        cursor: page.next_cursor,
        snapshots: [...own.state],
        baselinePending: page.has_more,
        ...(page.has_more ? {} : { syncedAt: new Date().toISOString() }),
      }, own.clientId);
      own.syncIncomplete = page.has_more;
    } catch (error) {
      own.state = new Map(saved.snapshots);
      own.syncIncomplete = saved.baselinePending !== false;
      throw error;
    }
    own.cursor = page.next_cursor;
    await ack();
    if (!page.has_more) break;
  }
  const after = await device(io, own, safe, failure);
  if (after.baseline_required || after.acknowledged_cursor !== own.cursor) throw failure("baseline_required");
  const saved = await access.save({ localAccess: true, invalidReason: null }, own.clientId);
  own.cachedAt = own.cacheAsOf = saved.syncedAt || null;
  own.baseline = false;
  own.syncIncomplete = false;
}
