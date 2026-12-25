import { requestJSON } from "./api";
import { isNetworkFailure } from "./offline";
import { saveDisplayZone } from "./preferences";
import {
  HubError,
  type AccessGate,
  type CachedMailBodyEntry,
  type CachedViewEntry,
  type SessionProof,
  type StoredAreaState,
  type StoredClient,
  type SyncSession,
} from "./types";

// Shared IndexedDB database name, store, keys, locks, and channel match web/shared/access.js
// so migrated SPA modules and legacy pages share one consistent local state.
const DB_NAME = "personal-hub-client-v24";
const STORE_NAME = "contexts";
const GATE_KEY = "shared:access-gate";
const CHANNEL_NAME = "personal-hub-access";
const SIGNED_OUT_CACHE = "personal-hub-signed-out";

const areaInvalid = (saved: StoredAreaState): boolean =>
  saved.localAccess === false &&
  (saved.invalidReason === "sync_generation_mismatch" ||
    saved.invalidReason === "sync_protocol_upgrade_required");

function freshState(): StoredAreaState {
  return {
    format: 2,
    client: null,
    generation: null,
    cursor: 0,
    snapshots: [],
    pending: null,
  };
}

function validClient(client: unknown): client is StoredClient {
  return (
    typeof (client as StoredClient | null)?.id === "string" &&
    /^[\w-]{1,64}$/.test((client as StoredClient).id)
  );
}

function validGeneration(value: unknown): value is string {
  return typeof value === "string" && /^[a-f0-9]{64}$/.test(value);
}

function authFailure(code: string, status = 0): HubError {
  const text =
    code === "invalid_access_key"
      ? "登录失败。请核对访问密钥后重试。"
      : status === 401
        ? "登录已失效。请重新登录。"
        : status === 429
          ? "登录尝试过多，请稍后再试。"
          : "无法接入：" + code;
  return new HubError(text, code, status);
}

let dbPromise: Promise<IDBDatabase> | null = null;
function openDatabase(): Promise<IDBDatabase> {
  if (!dbPromise) {
    dbPromise = new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open(DB_NAME, 1);
      request.onupgradeneeded = () => {
        request.result.createObjectStore(STORE_NAME);
      };
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => {
        dbPromise = null;
        reject(new Error("无法打开本地同步状态；请勿清空待确认操作后重试。"));
      };
    });
    dbPromise.catch(() => {});
  }
  return dbPromise;
}

async function idbTransaction<T>(
  mode: IDBTransactionMode,
  operate: (store: IDBObjectStore) => () => T,
  signal?: AbortSignal,
): Promise<T> {
  const database = await openDatabase();
  if (signal?.aborted) throw authFailure("cancelled");
  return new Promise<T>((resolve, reject) => {
    const tx = database.transaction(STORE_NAME, mode, {
      durability: "strict",
    });
    const result = operate(tx.objectStore(STORE_NAME));
    const abort = () => {
      try {
        tx.abort();
      } catch {
        // Ignore already-finished transaction aborts.
      }
    };
    signal?.addEventListener("abort", abort, { once: true });
    tx.oncomplete = () => {
      signal?.removeEventListener("abort", abort);
      try {
        resolve(result());
      } catch (error) {
        reject(error);
      }
    };
    tx.onabort = () => {
      signal?.removeEventListener("abort", abort);
      reject(
        signal?.aborted
          ? authFailure("cancelled")
          : new Error("无法完成本地同步状态操作。请保留此页面并重试。"),
      );
    };
  });
}

// Tracks in-flight Web Lock releases within this tab so SPA route switches and
// StrictMode double-mounts wait for the previous instance to release cleanly.
const pendingReleases = new Map<string, Promise<void>>();

export type CacheKind = "views" | "mailDetails";

export type CacheEntryMap = {
  views: CachedViewEntry;
  mailDetails: CachedMailBodyEntry;
};

export interface VerifiedSessionInfo {
  clientId: string;
  generation: string;
  timeZone?: string;
}

export interface AccessClient {
  restore(options?: { allowOffline?: boolean }): Promise<StoredAreaState>;
  save(
    values: Partial<StoredAreaState>,
    clientId?: string,
    cacheOwner?: SyncSession,
  ): Promise<StoredAreaState>;
  updateState(
    change:
      | Partial<StoredAreaState>
      | ((saved: StoredAreaState) => StoredAreaState),
    clientId?: string,
  ): Promise<StoredAreaState>;
  load(): Promise<StoredAreaState>;
  loadCache<K extends CacheKind>(
    kind: K,
    own: SyncSession,
  ): Promise<CacheEntryMap[K][]>;
  updateCache<K extends CacheKind>(
    kind: K,
    own: SyncSession,
    isCurrent: () => boolean,
    change: (entries: CacheEntryMap[K][]) => CacheEntryMap[K][],
  ): Promise<void>;
  headers(clientId: string): Record<string, string>;
  logout(): Promise<{ remotePending: boolean }>;
  invalidateLocal(reason: string): Promise<void>;
  assertAccess(): Promise<void>;
  onBlocked(handler: () => void): () => void;
  dispose(): void;
}

export interface SharedAuthClient {
  ownerAccess<T>(action: () => Promise<T>): Promise<T>;
  readGate(): Promise<AccessGate>;
  assertAccess(): Promise<void>;
  verifySession(options?: { force?: boolean }): Promise<VerifiedSessionInfo>;
  getVerifiedInfo(): VerifiedSessionInfo | null;
  headers(clientId: string): Record<string, string>;
  sharedApi<T = Record<string, unknown>>(
    path: string,
    method?: string,
    body?: unknown,
  ): Promise<T>;
  logout(): Promise<{ remotePending: boolean }>;
  invalidateGlobal(): Promise<void>;
  onBlocked(handler: () => void): () => void;
  dispose(): void;
}

export function createSharedAuth(): SharedAuthClient {
  let csrf: string | null = null;
  let verifiedClientId: string | null = null;
  let verifiedGeneration: string | null = null;
  let verifiedTimeZone: string | undefined;
  let blocked = false;
  let disposed = false;
  let gateQueue: Promise<unknown> = Promise.resolve();
  let verifying: Promise<VerifiedSessionInfo> | null = null;
  const blockedHandlers = new Set<() => void>();

  const channel =
    typeof BroadcastChannel === "function"
      ? new BroadcastChannel(CHANNEL_NAME)
      : null;

  function clearCredentials(): void {
    csrf = null;
    verifiedClientId = null;
    verifiedGeneration = null;
  }

  function notifyBlocked(): void {
    blocked = true;
    clearCredentials();
    for (const handler of blockedHandlers) {
      handler();
    }
  }

  function enqueueGateWrite<T>(action: () => Promise<T>): Promise<T> {
    const task = gateQueue.then(action);
    gateQueue = task.catch(() => {});
    return task;
  }

  function gateTransaction(
    change?: (gate: AccessGate) => AccessGate,
  ): Promise<AccessGate> {
    return idbTransaction(change ? "readwrite" : "readonly", (store) => {
      let result: AccessGate | undefined;
      let error: unknown;
      const request = store.get(GATE_KEY);
      function finish(gate: AccessGate) {
        try {
          if (
            gate.format !== 1 ||
            typeof gate.blocked !== "boolean" ||
            typeof gate.logoutPending !== "boolean" ||
            !Number.isSafeInteger(gate.revision) ||
            gate.revision < 0
          ) {
            throw new Error("本机访问状态损坏，已停止接入。");
          }
          result = change ? change(gate) : gate;
          if (change) store.put(result, GATE_KEY);
        } catch (cause) {
          error = cause;
        }
      }
      request.onsuccess = () => {
        if (request.result !== undefined) {
          finish(request.result as AccessGate);
          return;
        }
        // One-time compatibility with module-scoped exits made by older pages.
        const keysReq = store.getAllKeys();
        const valuesReq = store.getAll();
        valuesReq.onsuccess = () => {
          const contexts = (valuesReq.result as StoredAreaState[]).filter(
            (_, index) => !String(keysReq.result[index]).includes(":"),
          );
          finish({
            format: 1,
            revision: 0,
            blocked: contexts.some(
              (saved) =>
                saved.logoutPending ||
                (saved.localAccess === false && !areaInvalid(saved)),
            ),
            logoutPending: contexts.some(
              (saved) => saved.logoutPending === true,
            ),
          });
        };
      };
      return () => {
        if (error) throw error;
        return result as AccessGate;
      };
    });
  }

  const updateGate = (change: (gate: AccessGate) => AccessGate) =>
    enqueueGateWrite(() => gateTransaction(change));

  async function readGate(): Promise<AccessGate> {
    const gate = await gateTransaction();
    return gate.revision
      ? gate
      : updateGate((current) =>
          current.revision ? current : { ...current, revision: 1 },
        );
  }

  async function blockGate(logoutPending: boolean): Promise<AccessGate> {
    const gate = await updateGate((current) => ({
      ...current,
      blocked: true,
      logoutPending: current.logoutPending || logoutPending,
      revision: current.revision + 1,
    }));
    notifyBlocked();
    channel?.postMessage({ type: "blocked" });
    return gate;
  }

  async function assertAccess(): Promise<void> {
    const gate = await readGate();
    blocked = gate.blocked;
    if (blocked) {
      notifyBlocked();
      throw authFailure("unauthorized", 401);
    }
  }

  const ownerAccess = <T>(action: () => Promise<T>): Promise<T> => {
    if (!navigator.locks) {
      return Promise.reject(
        new Error("浏览器需要支持 Web Locks，才能安全保存待确认操作。"),
      );
    }
    return navigator.locks.request("personal-hub-owner-access", async () => {
      if (disposed) throw authFailure("cancelled");
      return await action();
    }) as Promise<T>;
  };

  function raw<T>(path: string, method = "GET", body?: unknown): Promise<T> {
    const reqHeaders: Record<string, string> = {};
    if (csrf) reqHeaders["X-Personal-Hub-CSRF"] = csrf;
    if (body !== undefined) reqHeaders["Content-Type"] = "application/json";
    return requestJSON<T>(
      path,
      { method, headers: reqHeaders, body },
      (code, status) => authFailure(code, status),
    );
  }

  function applySessionProof(proof: SessionProof): VerifiedSessionInfo {
    const clientId = proof.context?.receipt_namespace ?? "";
    const generation = proof.context?.sync_generation ?? "";
    if (
      proof.authenticated !== true ||
      !proof.csrf ||
      typeof proof.csrf !== "string" ||
      !validClient({ id: clientId }) ||
      !validGeneration(generation)
    ) {
      throw authFailure("invalid_session_response");
    }
    csrf = proof.csrf;
    verifiedClientId = clientId;
    verifiedGeneration = generation;
    verifiedTimeZone = proof.time_zone;
    saveDisplayZone(proof.time_zone);
    return { clientId, generation, timeZone: proof.time_zone };
  }

  async function finishLogout(): Promise<void> {
    try {
      applySessionProof(await raw<SessionProof>("/auth/session"));
      await raw("/auth/logout", "POST", {});
    } catch (error) {
      if ((error as Partial<HubError> | null)?.status !== 401) throw error;
    }
    clearCredentials();
    await updateGate((current) => ({
      ...current,
      blocked: true,
      logoutPending: false,
      revision: current.revision + 1,
    }));
    channel?.postMessage({ type: "blocked" });
  }

  async function verifySession({
    force = false,
  }: { force?: boolean } = {}): Promise<VerifiedSessionInfo> {
    const gate = await readGate();
    blocked = gate.blocked;
    if (gate.blocked) {
      notifyBlocked();
      if (gate.logoutPending) await finishLogout();
      throw authFailure("unauthorized", 401);
    }
    if (
      !force &&
      csrf &&
      verifiedClientId &&
      verifiedGeneration
    ) {
      return {
        clientId: verifiedClientId,
        generation: verifiedGeneration,
        timeZone: verifiedTimeZone,
      };
    }
    if (!verifying) {
      verifying = (async () => {
        try {
          const proof = await raw<SessionProof>("/auth/session");
          const info = applySessionProof(proof);
          if ((await readGate()).blocked) {
            throw authFailure("unauthorized", 401);
          }
          blocked = false;
          return info;
        } catch (error) {
          const hubError = error as HubError;
          if (hubError.status === 401) {
            await invalidateGlobal();
          }
          throw error;
        }
      })().finally(() => {
        verifying = null;
      });
    }
    return verifying;
  }

  function getVerifiedInfo(): VerifiedSessionInfo | null {
    if (blocked || !csrf || !verifiedClientId || !verifiedGeneration) {
      return null;
    }
    return {
      clientId: verifiedClientId,
      generation: verifiedGeneration,
      timeZone: verifiedTimeZone,
    };
  }

  function headers(clientId: string): Record<string, string> {
    if (blocked) throw authFailure("unauthorized", 401);
    if (!csrf || verifiedClientId !== clientId) {
      throw authFailure("cancelled");
    }
    return { "X-Personal-Hub-CSRF": csrf };
  }

  async function sharedApi<T = Record<string, unknown>>(
    path: string,
    method = "GET",
    body?: unknown,
  ): Promise<T> {
    await assertAccess();
    const info = getVerifiedInfo() ?? (await verifySession());
    const reqHeaders: Record<string, string> = {
      ...headers(info.clientId),
      "X-Personal-Hub-Generation": info.generation,
      "X-Personal-Hub-Sync-Protocol": "16",
    };
    if (body !== undefined) reqHeaders["Content-Type"] = "application/json";
    try {
      return await requestJSON<T>(
        path,
        { method, headers: reqHeaders, body },
        (code, status) => authFailure(code, status),
      );
    } catch (error) {
      const hubError = error as HubError;
      if (hubError.status === 401) {
        await invalidateGlobal();
      }
      throw error;
    }
  }

  async function logout(): Promise<{ remotePending: boolean }> {
    await blockGate(true);
    if (globalThis.caches) {
      await caches.open(SIGNED_OUT_CACHE).catch(() => {});
    }
    return ownerAccess(async () => {
      try {
        await finishLogout();
        return { remotePending: false };
      } catch {
        return { remotePending: true };
      }
    });
  }

  async function invalidateGlobal(): Promise<void> {
    clearCredentials();
    await blockGate(false);
  }

  if (channel) {
    channel.onmessage = (event: MessageEvent<{ type?: string }>) => {
      if (event.data?.type !== "blocked") return;
      readGate()
        .then((gate) => {
          if (!gate.blocked) return;
          notifyBlocked();
          if (!gate.logoutPending && blockedHandlers.size > 0) {
            window.location.replace("/login");
          }
        })
        .catch(() => notifyBlocked());
    };
  }

  const onFocus = () => {
    readGate()
      .then((gate) => {
        if (gate.blocked) notifyBlocked();
      })
      .catch(() => {});
  };
  window.addEventListener("focus", onFocus);

  function dispose(): void {
    if (disposed) return;
    disposed = true;
    window.removeEventListener("focus", onFocus);
    channel?.close();
    blockedHandlers.clear();
  }

  return {
    ownerAccess,
    readGate,
    assertAccess,
    verifySession,
    getVerifiedInfo,
    headers,
    sharedApi,
    logout,
    invalidateGlobal,
    onBlocked(handler) {
      blockedHandlers.add(handler);
      return () => {
        blockedHandlers.delete(handler);
      };
    },
    dispose,
  };
}

export function createModuleAccess(
  area: string,
  shared: SharedAuthClient,
): AccessClient {
  let state: StoredAreaState | null = null;
  let release: (() => void) | null = null;
  let held = false;
  let loading: Promise<void> | null = null;
  let closing = false;
  let writing = 0;
  let updates: Promise<unknown> = Promise.resolve();
  let disposed = false;

  const priorRelease = pendingReleases.get(area);
  let resolveLockDone: (() => void) | null = null;
  const lockDone = new Promise<void>((resolve) => {
    resolveLockDone = resolve;
  });

  const ready = (async () => {
    if (priorRelease) await priorRelease;
    if (closing) throw authFailure("cancelled");
    if (!navigator.locks) {
      throw new Error("浏览器需要支持 Web Locks，才能安全保存待确认操作。");
    }
    await new Promise<void>((resolve, reject) => {
      const request = navigator.locks.request(
        "personal-hub-" + area,
        {
          ifAvailable: true,
          mode: area === "entry" ? "shared" : "exclusive",
        },
        async (lock) => {
          if (!lock) {
            resolveLockDone?.();
            reject(
              new Error("此页面已在其他标签使用。请回到该标签，或先关闭它。"),
            );
            return;
          }
          if (closing) {
            resolveLockDone?.();
            reject(authFailure("cancelled"));
            return;
          }
          held = true;
          resolve();
          await new Promise<void>((done) => {
            release = done;
          });
          held = false;
          resolveLockDone?.();
        },
      );
      request.catch((error) => {
        resolveLockDone?.();
        reject(error);
      });
    });
  })();
  ready.catch(() => {});

  const onBeforeUnload = (event: BeforeUnloadEvent) => {
    if (writing > 0) {
      event.preventDefault();
      event.returnValue = "";
    }
  };
  const teardown = () => {
    if (closing) return;
    closing = true;
    pendingReleases.set(area, lockDone);
    void lockDone.finally(() => {
      if (pendingReleases.get(area) === lockDone) {
        pendingReleases.delete(area);
      }
    });
    void updates.finally(() => {
      held = false;
      if (release) {
        const done = release;
        release = null;
        done();
      }
    });
  };
  const onPageHide = () => {
    if (document.documentElement) document.documentElement.hidden = true;
    teardown();
  };
  const onPageShow = (event: PageTransitionEvent) => {
    if (event.persisted) window.location.reload();
  };

  window.addEventListener("beforeunload", onBeforeUnload);
  window.addEventListener("pagehide", onPageHide, { once: true });
  window.addEventListener("pageshow", onPageShow);

  async function transaction<T>(
    mode: IDBTransactionMode,
    operate: (store: IDBObjectStore) => () => T,
    signal?: AbortSignal,
  ): Promise<T> {
    if (mode === "readwrite" && !held) throw authFailure("cancelled");
    return idbTransaction(mode, operate, signal);
  }

  async function load(): Promise<StoredAreaState> {
    await ready;
    if (!held) throw new Error("页面同步上下文已关闭，请刷新。");
    if (!state) {
      if (!loading) {
        loading = transaction("readonly", (store) => {
          const request = store.get(area);
          return () => request.result as StoredAreaState | undefined;
        })
          .then((saved) => {
            state = saved ?? freshState();
          })
          .finally(() => {
            loading = null;
          });
      }
      await loading;
    }
    const current = state!;
    const pending = current.pending;
    if (
      current.format !== 2 ||
      !Number.isSafeInteger(current.cursor) ||
      current.cursor < 0 ||
      !Array.isArray(current.snapshots) ||
      (current.client !== null && !validClient(current.client)) ||
      (pending !== null &&
        (!current.client ||
          typeof pending?.path !== "string" ||
          !pending.path.startsWith("/") ||
          !["POST", "PUT", "PATCH", "DELETE"].includes(pending.method) ||
          typeof pending.generation !== "string" ||
          !pending.body ||
          typeof pending.body !== "object"))
    ) {
      throw new Error(
        "本地同步状态损坏。请恢复原状态或核对未确认操作，不能猜测继续。",
      );
    }
    return current;
  }

  function enqueueWrite<T>(
    action: () => Promise<T>,
    background = false,
  ): Promise<T> {
    if (closing) return Promise.reject(authFailure("cancelled"));
    if (!background) writing++;
    const task = updates.then(() => {
      if (background && closing) throw authFailure("cancelled");
      return action();
    });
    updates = task
      .catch(() => {})
      .finally(() => {
        if (!background) writing--;
      });
    return task;
  }

  function updateState(
    change:
      | Partial<StoredAreaState>
      | ((saved: StoredAreaState) => StoredAreaState),
    clientId?: string,
  ): Promise<StoredAreaState> {
    return enqueueWrite(async () => {
      const saved = await load();
      if (clientId !== undefined && saved.client?.id !== clientId) {
        throw authFailure("cancelled");
      }
      const next =
        typeof change === "function" ? change(saved) : { ...saved, ...change };
      await transaction("readwrite", (store) => {
        store.put(next, area);
        return () => undefined;
      });
      state = next;
      return next;
    });
  }

  const cacheKeys: Record<CacheKind, string> = {
    views: area + ":view-cache",
    mailDetails: area + ":mail-body-cache",
  };

  function checkCacheOwner(saved: StoredAreaState, own: SyncSession): void {
    if (
      closing ||
      own.controller.signal.aborted ||
      saved.client?.id !== own.clientId ||
      saved.generation !== own.generation ||
      saved.localAccess === false
    ) {
      throw authFailure("cancelled");
    }
  }

  async function loadCache<K extends CacheKind>(
    kind: K,
    own: SyncSession,
  ): Promise<CacheEntryMap[K][]> {
    if (kind === "mailDetails" && area !== "mail") return [];
    const saved = await load();
    checkCacheOwner(saved, own);
    const record = await transaction(
      "readonly",
      (store) => {
        const request = store.get(cacheKeys[kind]);
        return () =>
          request.result as
            | {
                clientId?: string;
                generation?: string;
                [key: string]: unknown;
              }
            | undefined;
      },
      own.controller.signal,
    );
    checkCacheOwner(state!, own);
    const entries = record?.[kind];
    if (
      record?.clientId === own.clientId &&
      record.generation === own.generation &&
      Array.isArray(entries)
    ) {
      return entries as CacheEntryMap[K][];
    }
    return [];
  }

  function updateCache<K extends CacheKind>(
    kind: K,
    own: SyncSession,
    isCurrent: () => boolean,
    change: (entries: CacheEntryMap[K][]) => CacheEntryMap[K][],
  ): Promise<void> {
    return enqueueWrite(async () => {
      if (!isCurrent()) return;
      const entries = await loadCache(kind, own);
      const next = change(entries);
      checkCacheOwner(state!, own);
      if (!isCurrent() || next === entries) return;
      await transaction(
        "readwrite",
        (store) => {
          store.put(
            {
              clientId: own.clientId,
              generation: own.generation,
              [kind]: next,
            },
            cacheKeys[kind],
          );
          return () => undefined;
        },
        own.controller.signal,
      );
    }, true);
  }

  async function restoreUnlocked({
    allowOffline = true,
  }: { allowOffline?: boolean } = {}): Promise<StoredAreaState> {
    await ready;
    if (closing) throw authFailure("cancelled");
    let saved = await load();
    await shared.assertAccess();
    if (saved.localAccess === false && !areaInvalid(saved)) {
      saved = await updateState((current) => ({
        ...current,
        localAccess: true,
        logoutPending: false,
        invalidReason: null,
      }));
    }
    try {
      const info = await shared.verifySession({ force: !allowOffline });
      await shared.assertAccess();
      const client: StoredClient = { id: info.clientId };
      if (saved.client && saved.client.id !== client.id) {
        if (saved.pending) throw authFailure("sync_generation_mismatch");
        saved = await updateState(() => freshState());
      }
      if (
        !saved.client ||
        saved.generation !== info.generation ||
        saved.localAccess === false
      ) {
        if (saved.pending && saved.pending.generation !== info.generation) {
          throw authFailure("sync_generation_mismatch");
        }
        saved = await updateState({
          client,
          generation: info.generation,
          localAccess: true,
          invalidReason: null,
        });
      }
      return saved;
    } catch (error) {
      if (
        allowOffline &&
        isNetworkFailure(error) &&
        !(await shared.readGate()).blocked &&
        saved.localAccess !== false &&
        validClient(saved.client) &&
        validGeneration(saved.generation)
      ) {
        return { ...saved, offline: true };
      }
      throw error;
    }
  }

  const restore = (options?: { allowOffline?: boolean }) =>
    shared.ownerAccess(() => restoreUnlocked(options));

  async function save(
    values: Partial<StoredAreaState>,
    clientId?: string,
    cacheOwner?: SyncSession,
  ): Promise<StoredAreaState> {
    if (!cacheOwner) return updateState(values, clientId);
    return updateState((saved) => {
      checkCacheOwner(saved, cacheOwner);
      if (typeof values.cursor === "number" && saved.cursor > values.cursor) {
        throw authFailure("cancelled");
      }
      return { ...saved, ...values };
    }, clientId);
  }

  function headers(clientId: string): Record<string, string> {
    if (!state?.client || state.client.id !== clientId) {
      throw authFailure("cancelled");
    }
    return shared.headers(clientId);
  }

  async function invalidateLocal(reason: string): Promise<void> {
    if (
      reason === "sync_generation_mismatch" ||
      reason === "sync_protocol_upgrade_required"
    ) {
      await updateState((saved) => ({
        ...saved,
        localAccess: false,
        invalidReason: reason,
      }));
    } else {
      await shared.invalidateGlobal();
    }
  }

  function dispose(): void {
    if (disposed) return;
    disposed = true;
    window.removeEventListener("beforeunload", onBeforeUnload);
    window.removeEventListener("pagehide", onPageHide);
    window.removeEventListener("pageshow", onPageShow);
    teardown();
  }

  return {
    restore,
    save,
    updateState,
    load,
    loadCache,
    updateCache,
    headers,
    logout: () => shared.logout(),
    invalidateLocal,
    assertAccess: () => shared.assertAccess(),
    onBlocked: (handler) => shared.onBlocked(handler),
    dispose,
  };
}
