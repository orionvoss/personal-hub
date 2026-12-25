import type { AccessClient } from "./storage";
import type {
  CachedViewEntry,
  ErrorFactory,
  HubError,
  SyncSession,
} from "./types";

// Explicit local copies of selected business reads. Authentication and sync are never cached.
export const isNetworkFailure = (error: unknown): boolean => {
  if (!error || typeof error !== "object") return false;
  const candidate = error as Partial<HubError>;
  return candidate.code === "network" && !candidate.status;
};

export const deletedSnapshot = Symbol("deleted snapshot");

export interface OfflinePolicy {
  isCacheable(url: URL, method: string): boolean;
  readSnapshot?(
    own: SyncSession,
    url: URL,
    deleted: typeof deletedSnapshot,
  ): unknown | typeof deletedSnapshot | null;
}

const TIME_PATH_RE =
  /^\/(?:todos(?:\/[\w-]+)?|projects(?:\/[\w-]+)?|events(?:\/[\w-]+)?|event-series(?:\/[\w-]+(?:\/exceptions|\/instances\/\d+)?)?|todo-series(?:\/(?:occurrences|[\w-]+))?)$/;
const FINANCE_PATH_RE =
  /^\/finance\/(?:accounts|transactions|categories|month|bill-periods|entries\/[\w-]+|bills(?:\/[\w-]+\/periods\/\d{4}-\d{2})?)$/;

export const homeOfflinePolicy: OfflinePolicy = {
  isCacheable(url, method) {
    if (method === "GET" && url.pathname === "/finance/recent") return true;
    if (method === "GET" && TIME_PATH_RE.test(url.pathname)) return true;
    if (method === "GET" && FINANCE_PATH_RE.test(url.pathname)) return true;
    return false;
  },
};

function parsedUrl(path: string): URL | null {
  try {
    const url = new URL(path, location.origin);
    if (url.origin !== location.origin) return null;
    url.searchParams.sort();
    return url;
  } catch {
    return null;
  }
}

export function cacheableView(
  path: string,
  method = "GET",
  policy?: OfflinePolicy,
): boolean {
  const url = parsedUrl(path);
  if (!url) return false;
  return !!policy?.isCacheable(url, method);
}

export function viewKey(path: string, method: string, body: unknown): string {
  const url = parsedUrl(path);
  const pathWithQuery = url ? url.pathname + url.search : path;
  return (
    method +
    " " +
    pathWithQuery +
    (method === "POST" ? " " + JSON.stringify(body) : "")
  );
}

export function offlineChanged(own: SyncSession, offline: boolean): void {
  own.offline = offline;
  window.dispatchEvent(
    new CustomEvent("personal-hub-offline-change", { detail: { offline } }),
  );
}

export async function rememberView(
  access: AccessClient,
  own: SyncSession,
  path: string,
  method: string,
  body: unknown,
  data: unknown,
  policy: OfflinePolicy | undefined,
  isCurrent: () => boolean,
): Promise<void> {
  if (!cacheableView(path, method, policy)) return;
  const encoded = JSON.stringify(data);
  const bytes = new TextEncoder().encode(encoded).length;
  if (bytes > 16 * 1024 * 1024) {
    own.cacheWarning = "此查询过大，未保存离线副本";
    return;
  }
  const entry: CachedViewEntry = {
    key: viewKey(path, method, body),
    clientId: own.clientId,
    generation: own.generation,
    savedAt: new Date().toISOString(),
    bytes,
    data: structuredClone(data),
  };
  try {
    await access.updateCache("views", own, isCurrent, (previous) => {
      const current = previous.find(
        (view) =>
          view.key === entry.key &&
          view.clientId === own.clientId &&
          view.generation === own.generation,
      );
      if (current?.bytes === bytes && JSON.stringify(current.data) === encoded) {
        return previous;
      }
      const views = [
        ...previous.filter(
          (view) =>
            view.key !== entry.key &&
            view.clientId === own.clientId &&
            view.generation === own.generation,
        ),
        entry,
      ];
      let total = views.reduce((sum, view) => sum + (view.bytes || 0), 0);
      while (views.length > 80 || total > 32 * 1024 * 1024) {
        const dropped = views.shift();
        total -= dropped?.bytes || 0;
      }
      return views;
    });
  } catch (error) {
    const code = (error as Partial<HubError> | null)?.code;
    if (code !== "cancelled") {
      own.cacheWarning = "离线副本未能保存；在线结果仍有效";
    }
  }
}

export async function cachedView<T>(
  access: AccessClient,
  own: SyncSession,
  path: string,
  method: string,
  body: unknown,
  failure: ErrorFactory,
  policy?: OfflinePolicy,
): Promise<T> {
  const url = parsedUrl(path);
  if (!url || !policy?.isCacheable(url, method)) {
    throw failure("offline_unavailable");
  }
  await access.assertAccess();
  const saved = await access.load();
  if (saved.client?.id !== own.clientId || saved.generation !== own.generation) {
    throw failure("sync_generation_mismatch");
  }
  if (saved.localAccess === false) {
    throw failure(
      saved.invalidReason || "unauthorized",
      saved.invalidReason?.startsWith("sync_") ? 0 : 401,
    );
  }
  const views = await access.loadCache("views", own);
  const key = viewKey(path, method, body);
  const view = views.find(
    (item) =>
      item.key === key &&
      item.clientId === own.clientId &&
      item.generation === own.generation,
  );
  const snapshot =
    method === "GET" && !url.search && policy.readSnapshot
      ? policy.readSnapshot(own, url, deletedSnapshot)
      : null;
  if (snapshot && (!view || !saved.syncedAt || view.savedAt <= saved.syncedAt)) {
    if (snapshot === deletedSnapshot) throw failure("not_found", 404);
    own.cachedAt = own.cacheAsOf = saved.syncedAt || null;
    offlineChanged(own, true);
    return snapshot as T;
  }
  if (!view) throw failure("offline_cache_miss");
  own.cachedAt = own.cacheAsOf = view.savedAt;
  offlineChanged(own, true);
  return structuredClone(view.data) as T;
}
