import { saveDisplayZone } from "./preferences.js";
import { isNetworkFailure, offlineChanged } from "/assets/shared/offline.js";

function validateRecord(snapshot, _safe, fail) {
  if (snapshot.deleted ? snapshot.content !== null : typeof snapshot.content !== "string")
    throw fail("invalid_baseline");
}

// Apply complete typed snapshots in sequence order. Cross-page links can still be incomplete.
// Only the caller finishing every page may mark a recovery baseline complete.
export function applyChanges(page, state, safe, fail, cursor, schema = {}) {
  if (!Array.isArray(page.changes) || typeof page.has_more !== "boolean") throw fail("invalid_baseline");
  let sequence = cursor;
  const staged = new Map();
  const entities = schema.entities || {};
  for (const change of page.changes) {
    const entity = change?.entity_type;
    let validator;
    if (entity === "record") validator = validateRecord;
    else if (typeof entity === "string" && Object.hasOwn(entities, entity)) validator = entities[entity];
    if (typeof validator !== "function") throw fail("sync_protocol_upgrade_required");
    const snapshot = change[entity];
    if (typeof snapshot?.id !== "string" || !/^[\w-]{1,64}$/.test(snapshot.id)
        || typeof snapshot.deleted !== "boolean") throw fail("invalid_baseline");
    safe(change.sequence);
    safe(snapshot.version);
    if (cursor !== undefined && change.sequence !== ++sequence) throw fail("invalid_baseline");
    const key = entity + ":" + snapshot.id;
    const prior = staged.get(key) || state.get(key);
    if (snapshot.version !== (prior?.version || 0) + 1) throw fail("invalid_baseline_version");
    validator(snapshot, safe, fail);
    staged.set(key, snapshot);
  }
  if (cursor !== undefined && (page.next_cursor !== sequence || !Number.isSafeInteger(page.high_watermark) || page.high_watermark < sequence || (page.has_more && !page.changes.length) || (!page.has_more && page.high_watermark !== sequence))) throw fail("invalid_baseline");
  for (const [key, snapshot] of staged) state.set(key, snapshot);
}
export function validateLinks(state, schema = {}) {
  for (const check of schema.linkValidators || []) check(state);
}

function checkedDevice(me, own, safe, failure) {
  if (me.sync_protocol !== 16) throw failure("sync_protocol_upgrade_required");
  if (me.device_id !== own.clientId || typeof me.sync_generation !== "string"
      || !/^[0-9a-f]{64}$/.test(me.sync_generation)
      || typeof me.baseline_required !== "boolean" || me.sync_scope !== undefined) throw failure("invalid_device_response");
  if (own.generation && own.generation !== me.sync_generation) throw failure("sync_generation_mismatch");
  safe(me.acknowledged_cursor);
  if (me.acknowledged_cursor > own.cursor) {
    throw new Error("服务端进度领先本地状态。请恢复原状态或明确重新接入。");
  }
  if (me.time_zone) saveDisplayZone(me.time_zone);
  return me;
}

async function device(io, own, safe, failure) {
  return checkedDevice(await io.api("/devices/me", "GET", undefined, own, true), own, safe, failure);
}

export async function activateSync(io, access, saved, safe, failure, schema = {}) {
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
    try { await rebuildBaseline(io, access, own, safe, failure, schema); }
    catch (error) {
      if (isNetworkFailure(error) && own === io.session) offlineChanged(own, true);
      throw error;
    }
  };
  if (own.offline) { offlineChanged(own, true); previous?.controller.abort(); return own; }
  try {
    const me = saved.checkedDevice ? checkedDevice(saved.checkedDevice, own, safe, failure)
      : await device(io, own, safe, failure);
    if (own.generation !== me.sync_generation) {
      own.generation = me.sync_generation;
      await access.save({ generation: own.generation }, own.clientId);
    }
    if (saved.checkedDevice && me.high_watermark === own.cursor &&
        confirmed(saved, own, io, me.baseline_required, me.acknowledged_cursor)) {
      // Only live discovery can certify an unchanged context. Never persist this hint.
      own.baseline = false;
    } else {
      await rebuildBaseline(io, access, own, safe, failure, schema, me);
    }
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

export function rebuildBaseline(io, access, own, safe, failure, schema = {}, checkedDevice) {
  if (own !== io.session) return Promise.reject(failure("cancelled"));
  if (own.offline) return Promise.resolve();
  if (own.syncPromise) return own.syncPromise;
  own.syncing = true;
  io.lock();
  own.syncPromise = pullBaseline(io, access, own, safe, failure, schema, checkedDevice).catch(async (error) => {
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

function confirmed(saved, own, io, baselineRequired, acknowledged) {
  return own.syncIncomplete === false
    && saved.baselinePending === false && saved.localAccess === true && saved.invalidReason === null
    && saved.client?.id === own.clientId && saved.generation === own.generation
    && saved.cursor === own.cursor && saved.pending === null && io.pending === null
    && !baselineRequired && acknowledged === own.cursor;
}

async function pullBaseline(io, access, own, safe, failure, schema, checkedDevice) {
  const me = checkedDevice ?? await device(io, own, safe, failure);
  let acknowledged = me.acknowledged_cursor, baselineRequired = me.baseline_required;
  async function ack() {
    const result = await io.api("/sync/ack", "POST", { cursor: own.cursor }, own);
    if (result.acknowledged_cursor !== own.cursor) throw failure("invalid_baseline_ack");
    acknowledged = own.cursor;
  }
  // A previous attempt may have committed the page to IndexedDB but lost the ACK.
  if (acknowledged < own.cursor) {
    await ack();
    if (baselineRequired) baselineRequired = (await device(io, own, safe, failure)).baseline_required;
  }
  while (true) {
    const page = await io.api("/sync/changes?after=" + own.cursor + "&limit=200", "GET", undefined, own);
    const saved = await access.load();
    try {
      applyChanges(page, own.state, safe, failure, own.cursor, schema);
      if (!page.changes.length && confirmed(saved, own, io, baselineRequired, acknowledged)) {
        // The pull already rechecked session, scope and generation after the live cursor check.
        own.baseline = false;
        return;
      }
      if (page.changes.length) io.snapshotsChanged?.(own);
      if (!page.has_more) validateLinks(own.state, schema);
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
    if (page.changes.length && own === io.session) io.changesApplied?.(page.changes);
    if (acknowledged < own.cursor || baselineRequired) await ack();
    if (!page.has_more) break;
  }
  const after = await device(io, own, safe, failure);
  if (after.baseline_required || after.acknowledged_cursor !== own.cursor) throw failure("baseline_required");
  let saved = await access.load();
  if (saved.localAccess !== true || saved.invalidReason !== null)
    saved = await access.save({ localAccess: true, invalidReason: null }, own.clientId);
  own.cachedAt = own.cacheAsOf = saved.syncedAt || null;
  own.baseline = false;
  own.syncIncomplete = false;
}
