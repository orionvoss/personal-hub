// Explicit local copies of selected business reads. Authentication and sync are never cached.
export const isNetworkFailure = (error) => error?.code === "network" && !error.status;
const deletedSnapshot = Symbol("deleted snapshot");

function parsed(path) {
  const url = new URL(path, location.origin);
  if (url.origin !== location.origin) return null;
  url.searchParams.sort();
  return url;
}
export function cacheableView(path, method = "GET") {
  const url = parsed(path); if (!url) return false;
  if (method === "POST") return url.pathname === "/calendar/resolve-time" && !url.search;
  return method === "GET" && /^(?:\/todos(?:\/[\w-]+)?|\/projects(?:\/[\w-]+)?|\/events(?:\/[\w-]+)?|\/event-series(?:\/[\w-]+(?:\/exceptions|\/instances\/\d+)?)?|\/todo-series(?:\/(?:occurrences|[\w-]+))?|\/finance\/(?:accounts|transactions|categories|month|bill-periods|entries\/[\w-]+|bills(?:\/[\w-]+\/periods\/\d{4}-\d{2})?))$/.test(url.pathname);
}
function viewKey(path, method, body) {
  const url = parsed(path);
  return method + " " + url.pathname + url.search + (method === "POST" ? " " + JSON.stringify(body) : "");
}
export function offlineChanged(own, offline) {
  own.offline = offline;
  if (offline) own.baseline = false; // Local editing is not permission to send; commit checks offline separately.
  window.dispatchEvent(new CustomEvent("personal-hub-offline-change", { detail: { offline } }));
}
export async function rememberView(access, own, path, method, body, data) {
  if (!cacheableView(path, method)) return;
  const encoded = JSON.stringify(data), bytes = new TextEncoder().encode(encoded).length;
  if (bytes > 16 * 1024 * 1024) { own.cacheWarning = "此查询过大，未保存离线副本"; return; }
  const entry = { key: viewKey(path, method, body), clientId: own.clientId, generation: own.generation,
    savedAt: new Date().toISOString(), bytes, data: structuredClone(data) };
  try {
    await access.updateState((saved) => {
      if (saved.generation !== own.generation) throw new Error("缓存世代已改变");
      const views = [...(saved.views || []).filter((view) => view.key !== entry.key && view.clientId === own.clientId && view.generation === own.generation), entry];
      let total = views.reduce((sum, view) => sum + (view.bytes || 0), 0);
      while (views.length > 80 || total > 32 * 1024 * 1024) total -= views.shift().bytes || 0;
      return { ...saved, views };
    }, own.clientId);
  } catch (_) { own.cacheWarning = "离线副本未能保存；在线结果仍有效"; }
}
function snapshotRead(own, url) {
  if (own.syncIncomplete || url.search) return null;
  const match = /^\/(todos|projects|events|event-series|todo-series)\/([\w-]+)$/.exec(url.pathname);
  if (match) {
    const type = { todos: "todo", projects: "project", events: "event", "event-series": "series", "todo-series": "todo_series" }[match[1]];
    const snapshot = own.state.get(type + ":" + match[2]);
    if (!snapshot) return null;
    if (snapshot.deleted) return deletedSnapshot;
    const response = { [type]: structuredClone(snapshot) };
    if (type === "todo_series") response.rule_locked = !!snapshot.data.ended_on ||
      [...own.state.values()].some((item) => item.source?.series_id === snapshot.id);
    return response;
  }
  const finance = /^\/finance\/entries\/([\w-]+)$/.exec(url.pathname);
  if (finance) {
    const snapshot = own.state.get("finance:" + finance[1]);
    return snapshot?.deleted ? deletedSnapshot : snapshot ? { finance: structuredClone(snapshot) } : null;
  }
  if (url.pathname === "/projects") return { projects: [...own.state.entries()].filter(([key, value]) => key.startsWith("project:") && !value.deleted).map(([, value]) => structuredClone(value)) };
  if (url.pathname === "/todos") return { todos: [...own.state.entries()].filter(([key, value]) => key.startsWith("todo:") && !value.deleted).map(([, value]) => structuredClone(value)) };
  return null;
}
export async function cachedView(access, own, path, method, body, failure) {
  if (!cacheableView(path, method)) throw failure("offline_unavailable");
  await access.assertAccess();
  const saved = await access.load();
  if (saved.client?.id !== own.clientId || saved.generation !== own.generation) throw failure("sync_generation_mismatch");
  if (saved.localAccess === false) throw failure(saved.invalidReason || "unauthorized",
    saved.invalidReason?.startsWith("sync_") ? 0 : 401);
  const view = (saved.views || []).find((item) => item.key === viewKey(path, method, body)
    && item.clientId === own.clientId && item.generation === own.generation);
  const snapshot = method === "GET" ? snapshotRead(own, parsed(path)) : null;
  if (snapshot && (!view || !saved.syncedAt || view.savedAt <= saved.syncedAt)) {
    if (snapshot === deletedSnapshot) throw failure("not_found", 404);
    own.cachedAt = own.cacheAsOf = saved.syncedAt || null; offlineChanged(own, true); return snapshot;
  }
  if (!view) throw failure("offline_cache_miss");
  own.cachedAt = own.cacheAsOf = view.savedAt; offlineChanged(own, true);
  return structuredClone(view.data);
}
