import { isNetworkFailure, offlineChanged } from "/assets/shared/offline.js";

// Stage the latest revision of each changed object. Sequence gaps and skipped versions
// are normal. Publish only complete pages together with their module cursor.
export async function activateModule(io, access, saved, scope, schema, failure) {
  const own = {
    clientId: saved.client.id, generation: saved.generation,
    controller: new AbortController(), offline: !!saved.offline,
    state: new Map(saved.snapshots), cursor: saved.cursor,
    cachedAt: saved.syncedAt, cacheAsOf: saved.syncedAt,
  };
  io.session?.controller.abort();
  io.session = own;
  offlineChanged(own, own.offline);
  if (!scope) return own;

  function safe(n) {
    if (!Number.isSafeInteger(n) || n < 0) throw failure("invalid_sequence");
    return n;
  }
  // Online state may advance even when the atomic snapshot write fails.
  let persistedCursor = saved.syncedAt ? saved.cursor : null;
  const saveWarning = "本机副本未能保存，在线数据仍可用。";
  async function read() {
    const state = new Map(own.state), changes = [];
    let cursor = own.cursor;
    do {
      const page = await io.api("/sync/modules/" + scope + "/changes?current=true&limit=200&after=" + cursor);
      if (page.scope !== scope || !Array.isArray(page.changes) || typeof page.has_more !== "boolean")
        throw failure("invalid_response");
      let last = cursor;
      for (const change of page.changes) {
        const kind = change.entity_type, item = change[kind];
        if (!Object.hasOwn(schema.entities, kind) || typeof item?.id !== "string" ||
            !/^[\w-]{1,64}$/.test(item.id) || typeof item.deleted !== "boolean" ||
            safe(change.sequence) <= last || safe(item.version) <= (state.get(kind + ":" + item.id)?.version || 0))
          throw failure("invalid_response");
        schema.entities[kind](item, safe, failure);
        state.set(kind + ":" + item.id, item);
        changes.push(change);
        last = change.sequence;
      }
      cursor = safe(page.next_cursor);
      if (cursor < last || cursor > safe(page.high_watermark) ||
          (page.has_more ? !page.changes.length || cursor !== last || cursor === page.high_watermark : cursor !== page.high_watermark))
        throw failure("invalid_response");
      if (!page.has_more) break;
    } while (true);
    if (own !== io.session) throw failure("cancelled");
    for (const check of schema.linkValidators || []) check(state);
    if (cursor === persistedCursor) return;
    own.state = state;
    own.cursor = cursor;
    const syncedAt = new Date().toISOString();
    if (changes.length) {
      io.snapshotsChanged?.(own);
      io.changesApplied?.(changes);
    }
    try {
      await access.save({ cursor, snapshots: [...state], syncedAt }, own.clientId, own);
      persistedCursor = cursor;
      own.cachedAt = own.cacheAsOf = syncedAt;
      if (own.cacheWarning === saveWarning) delete own.cacheWarning;
    } catch {
      own.cacheWarning = saveWarning;
    }
  }
  const required = scope === "vault" || scope === "mail";
  let reading;
  io.sync = async () => {
    if (own !== io.session || own.offline) return;
    while (reading) await reading;
    if (own !== io.session || own.offline) return;
    reading = read();
    try { await reading; }
    catch (error) {
      if (required && own === io.session && isNetworkFailure(error) && own.cachedAt) offlineChanged(own, true);
      throw error;
    } finally { reading = null; }
  };
  if (required) {
    if (!own.offline) {
      try { await io.sync(); }
      catch (error) { if (!own.offline) throw error; }
    }
  } else {
    io.refreshCache = () => { void io.sync().catch(() => { own.cacheWarning = "本机副本未能更新。"; }); };
    io.refreshCache();
  }
  return own;
}
