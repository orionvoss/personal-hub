// Explicit local copies of selected business reads. Authentication and sync are never cached.
export const isNetworkFailure = (error) => error?.code === "network" && !error.status;
export const deletedSnapshot = Symbol("deleted snapshot");

function parsed(path) {
  const url = new URL(path, location.origin);
  if (url.origin !== location.origin) return null;
  url.searchParams.sort();
  return url;
}
export function cacheableView(path, method = "GET", policy) {
  const url = parsed(path);
  if (!url) return false;
  return !!policy?.isCacheable?.(url, method);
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
export async function rememberView(access, own, path, method, body, data, policy, isCurrent) {
  if (!cacheableView(path, method, policy)) return;
  const encoded = JSON.stringify(data), bytes = new TextEncoder().encode(encoded).length;
  if (bytes > 16 * 1024 * 1024) { own.cacheWarning = "此查询过大，未保存离线副本"; return; }
  const entry = { key: viewKey(path, method, body), clientId: own.clientId, generation: own.generation,
    savedAt: new Date().toISOString(), bytes, data: structuredClone(data) };
  try {
    await access.updateCache("views", own, isCurrent, (previous) => {
      const current = previous.find((view) => view.key === entry.key && view.clientId === own.clientId && view.generation === own.generation);
      if (current?.bytes === bytes && JSON.stringify(current.data) === encoded) return previous;
      const views = [...previous.filter((view) => view.key !== entry.key && view.clientId === own.clientId && view.generation === own.generation), entry];
      let total = views.reduce((sum, view) => sum + (view.bytes || 0), 0);
      while (views.length > 80 || total > 32 * 1024 * 1024) total -= views.shift().bytes || 0;
      return views;
    });
  } catch (error) {
    if (error.code !== "cancelled") own.cacheWarning = "离线副本未能保存；在线结果仍有效";
  }
}
export async function cachedView(access, own, path, method, body, failure, policy) {
  const url = parsed(path);
  if (!url || !policy?.isCacheable?.(url, method)) throw failure("offline_unavailable");
  await access.assertAccess();
  const saved = await access.load();
  if (saved.client?.id !== own.clientId || saved.generation !== own.generation) throw failure("sync_generation_mismatch");
  if (saved.localAccess === false) throw failure(saved.invalidReason || "unauthorized",
    saved.invalidReason?.startsWith("sync_") ? 0 : 401);
  const view = (await access.loadCache("views", own)).find((item) => item.key === viewKey(path, method, body)
    && item.clientId === own.clientId && item.generation === own.generation);
  const snapshot = method === "GET" && !own.syncIncomplete && !url.search && policy?.readSnapshot
    ? policy.readSnapshot(own, url, deletedSnapshot)
    : null;
  if (snapshot && (!view || !saved.syncedAt || view.savedAt <= saved.syncedAt)) {
    if (snapshot === deletedSnapshot) throw failure("not_found", 404);
    own.cachedAt = own.cacheAsOf = saved.syncedAt || null; offlineChanged(own, true); return snapshot;
  }
  if (!view) throw failure("offline_cache_miss");
  own.cachedAt = own.cacheAsOf = view.savedAt; offlineChanged(own, true);
  return structuredClone(view.data);
}
