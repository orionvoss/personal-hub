import {
  cacheableView,
  cachedView,
  isNetworkFailure,
  offlineChanged,
  rememberView,
  type OfflinePolicy,
} from "./offline";
import type { AccessClient } from "./storage";
import type {
  ErrorFactory,
  HubError,
  PendingWriteItem,
  SyncSession,
  WorkspaceIO,
} from "./types";

function isObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function validVersionReceipt(
  data: Record<string, unknown>,
  field: string,
  expectedId: string,
  baseVersion: number,
): boolean {
  const snapshot = data[field];
  return (
    typeof data.sequence === "number" &&
    Number.isSafeInteger(data.sequence) &&
    data.sequence > 0 &&
    isObject(snapshot) &&
    snapshot.id === expectedId &&
    typeof snapshot.version === "number" &&
    Number.isSafeInteger(snapshot.version) &&
    snapshot.version === baseVersion + 1
  );
}

export function validUnchangedReceipt(
  data: Record<string, unknown>,
  field: string,
): boolean {
  return (
    data.unchanged === true &&
    data[field] === null &&
    data.sequence === null &&
    typeof data.reference_sequence === "number" &&
    Number.isSafeInteger(data.reference_sequence) &&
    data.reference_sequence >= 0 &&
    (data.changes === undefined ||
      (Array.isArray(data.changes) && data.changes.length === 0))
  );
}

export function validCompositeReceipt(
  data: Record<string, unknown>,
  field: string,
  expectedId: string,
  baseVersion: number,
  validateSnapshot?: (snapshot: Record<string, unknown>) => boolean,
): boolean {
  if (!validVersionReceipt(data, field, expectedId, baseVersion)) return false;
  if (!Array.isArray(data.changes) || data.changes.length < 1) return false;
  let lastSequence = 0;
  let matchedTarget = false;
  for (const entry of data.changes) {
    if (!isObject(entry)) return false;
    const seq = entry.sequence;
    if (
      typeof seq !== "number" ||
      !Number.isSafeInteger(seq) ||
      seq <= lastSequence
    ) {
      return false;
    }
    lastSequence = seq;
    const snapshot = entry[field];
    if (
      !isObject(snapshot) ||
      typeof snapshot.id !== "string" ||
      typeof snapshot.version !== "number" ||
      !Number.isSafeInteger(snapshot.version) ||
      snapshot.version <= 0
    ) {
      return false;
    }
    if (validateSnapshot && !validateSnapshot(snapshot)) return false;
    if (snapshot.id === expectedId && snapshot.version === baseVersion + 1) {
      matchedTarget = true;
    }
  }
  return lastSequence === data.sequence && matchedTarget;
}

function checkEntry(response: Response, failure: ErrorFactory): void {
  if (
    response.status === 404 &&
    response.headers.get("x-entry-state") === "denied"
  ) {
    window.location.replace("/");
    throw failure("unauthorized", 401);
  }
}

export interface RequestJSONOptions {
  method: string;
  headers: Record<string, string>;
  body?: unknown;
  signal?: AbortSignal;
}

export async function requestJSON<T = Record<string, unknown>>(
  path: string,
  { method, headers, body, signal }: RequestJSONOptions,
  failure: ErrorFactory,
): Promise<T> {
  let response: Response;
  let data: unknown;
  try {
    response = await fetch(path, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      credentials: "same-origin",
      mode: "same-origin",
      redirect: "error",
      cache: "no-store",
      signal,
    });
  } catch {
    throw failure(signal?.aborted ? "cancelled" : "network");
  }
  if (signal?.aborted) throw failure("cancelled");
  checkEntry(response, failure);
  if (response.status === 401) throw failure("unauthorized", 401);
  try {
    data = await response.json();
  } catch {
    throw failure(
      signal?.aborted ? "cancelled" : "invalid_response",
      response.status,
    );
  }
  if (!isObject(data)) throw failure("invalid_response", response.status);
  if (!response.ok) {
    if (typeof data.error !== "string") {
      throw failure("invalid_response", response.status);
    }
    throw failure(data.error, response.status, data);
  }
  return data as T;
}

async function handleSyncFailure(
  io: WorkspaceIO,
  access: AccessClient,
  own: SyncSession,
  disconnect: (error?: HubError) => void,
  error: HubError,
): Promise<void> {
  if (
    error.code === "unauthorized" ||
    error.code === "sync_generation_mismatch" ||
    error.code === "sync_protocol_upgrade_required"
  ) {
    io.beforeLogout?.();
    try {
      await access.invalidateLocal(error.code);
    } finally {
      if (own === io.session) disconnect(error);
    }
  }
}

export function createSyncApi(
  io: WorkspaceIO,
  access: AccessClient,
  failure: ErrorFactory,
  disconnect: (error?: HubError) => void,
  options: { offline?: OfflinePolicy } = {},
) {
  return async <T = Record<string, unknown>>(
    path: string,
    method = "GET",
    body?: unknown,
    own: SyncSession | null = io.session,
    discovery = false,
  ): Promise<T> => {
    if (!own || own !== io.session) throw failure("cancelled");
    try {
      await access.assertAccess();
      if (own !== io.session) throw failure("cancelled");
      if (own.offline) {
        return await cachedView<T>(
          access,
          own,
          path,
          method,
          body,
          failure,
          options.offline,
        );
      }
      const headers = access.headers(own.clientId);
      if (!discovery) {
        headers["X-Personal-Hub-Generation"] = own.generation;
        headers["X-Personal-Hub-Sync-Protocol"] = "16";
      }
      if (body !== undefined) headers["Content-Type"] = "application/json";
      const data = await requestJSON<T>(
        path,
        { method, headers, body, signal: own.controller.signal },
        failure,
      );
      if (own !== io.session) throw failure("cancelled");
      if (!discovery) {
        void rememberView(
          access,
          own,
          path,
          method,
          body,
          data,
          options.offline,
          () => own === io.session,
        );
      }
      return data;
    } catch (error) {
      if (own !== io.session) throw failure("cancelled");
      let finalError = error as HubError;
      if (
        isNetworkFailure(finalError) &&
        !discovery &&
        cacheableView(path, method, options.offline)
      ) {
        offlineChanged(own, true);
        try {
          return await cachedView<T>(
            access,
            own,
            path,
            method,
            body,
            failure,
            options.offline,
          );
        } catch (cachedError) {
          finalError = cachedError as HubError;
        }
      }
      await handleSyncFailure(io, access, own, disconnect, finalError);
      throw finalError;
    }
  };
}

function uploadWithProgress(
  url: URL,
  options: {
    headers: Record<string, string>;
    body: XMLHttpRequestBodyInit;
    signal: AbortSignal;
    progress: (loaded: number, total: number) => void;
  },
  failure: ErrorFactory,
): Promise<Response> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    const abort = () => xhr.abort();
    function finish(
      callback: (value: Response | HubError) => void,
      value: Response | HubError,
    ) {
      options.signal.removeEventListener("abort", abort);
      callback(value);
    }
    xhr.open("POST", url.href);
    for (const [name, value] of Object.entries(options.headers)) {
      xhr.setRequestHeader(name, value);
    }
    xhr.upload.onprogress = ({ loaded, total, lengthComputable }) => {
      if (!options.signal.aborted && lengthComputable) {
        options.progress(loaded, total);
      }
    };
    xhr.onload = () => {
      if (xhr.responseURL !== url.href || !xhr.status) {
        finish(reject as (v: Response | HubError) => void, failure("network"));
        return;
      }
      finish(
        resolve as (v: Response | HubError) => void,
        new Response(xhr.responseText || null, {
          status: xhr.status,
          headers: { "x-entry-state": xhr.getResponseHeader("x-entry-state") ?? "" },
        }),
      );
    };
    xhr.onabort = () =>
      finish(reject as (v: Response | HubError) => void, failure("cancelled"));
    xhr.onerror = () =>
      finish(reject as (v: Response | HubError) => void, failure("network"));
    if (options.signal.aborted) {
      finish(reject as (v: Response | HubError) => void, failure("cancelled"));
      return;
    }
    options.signal.addEventListener("abort", abort, { once: true });
    try {
      xhr.send(options.body);
    } catch {
      finish(reject as (v: Response | HubError) => void, failure("network"));
    }
  });
}

export function createBinaryApi(
  io: WorkspaceIO,
  access: AccessClient,
  failure: ErrorFactory,
  disconnect: (error?: HubError) => void,
  fallbackCode: string,
) {
  return async (
    path: string,
    {
      method = "GET",
      body,
      progress,
    }: {
      method?: string;
      body?: BodyInit;
      progress?: (loaded: number, total: number) => void;
    } = {},
  ): Promise<Response> => {
    const own = io.session;
    if (!own || own.offline) throw failure("offline_unavailable");
    const url = new URL(path, location.origin);
    const signal = own.controller.signal;
    if (url.origin !== location.origin || url.username || url.password) {
      throw failure("invalid_binary_path");
    }
    try {
      await access.assertAccess();
      if (own !== io.session || signal.aborted) throw failure("cancelled");
      const headers: Record<string, string> = {
        ...access.headers(own.clientId),
        "X-Personal-Hub-Generation": own.generation,
        "X-Personal-Hub-Sync-Protocol": "16",
      };
      if (body !== undefined) headers["Content-Type"] = "application/octet-stream";
      let response: Response;
      try {
        response =
          progress && method === "POST" && body !== undefined
            ? await uploadWithProgress(
                url,
                {
                  headers,
                  body: body as XMLHttpRequestBodyInit,
                  signal,
                  progress,
                },
                failure,
              )
            : await fetch(url, {
                method,
                headers,
                body,
                signal,
                credentials: "same-origin",
                redirect: "error",
                mode: "same-origin",
                cache: "no-store",
              });
      } catch {
        throw failure(signal.aborted ? "cancelled" : "network");
      }
      if (own !== io.session || signal.aborted) throw failure("cancelled");
      checkEntry(response, failure);
      if (response.status === 401) throw failure("unauthorized", 401);
      if (!response.ok) {
        const value = (await response.json().catch(() => null)) as {
          error?: unknown;
        } | null;
        throw failure(
          typeof value?.error === "string" ? value.error : fallbackCode,
          response.status,
        );
      }
      return response;
    } catch (error) {
      if (own !== io.session || signal.aborted) throw failure("cancelled");
      await handleSyncFailure(io, access, own, disconnect, error as HubError);
      throw error;
    }
  };
}

function knownRejection(error: HubError): boolean {
  const recoveryGate =
    error.code.startsWith("sync_") || error.code.startsWith("module_sync_");
  return (
    !recoveryGate &&
    error.status >= 400 &&
    error.status < 500 &&
    error.status !== 401 &&
    error.status !== 408 &&
    error.status !== 429 &&
    typeof error.data?.error === "string" &&
    error.data.error === error.code
  );
}

export function writeResultUnknown(io: WorkspaceIO): boolean {
  return !!io.pending && io.pending.phase !== "sending" && !io.pending.result;
}

export interface PendingWritesConfig {
  failure: ErrorFactory;
  canCommit: () => boolean;
  confirmed: (
    result: Record<string, unknown>,
    item: PendingWriteItem,
    reload: () => Promise<void> | void,
  ) => Promise<void> | void;
  settle?: (
    result: Record<string, unknown>,
    item: PendingWriteItem,
  ) => Promise<void> | void;
  rejected: (error: HubError, item: PendingWriteItem) => void;
  show: (error: HubError, item?: PendingWriteItem) => void;
  disconnect: (error?: HubError) => void;
  validReceipt: (
    item: PendingWriteItem,
    result: Record<string, unknown>,
  ) => Promise<boolean> | boolean;
}

export function createPendingWrites(
  io: WorkspaceIO,
  access: AccessClient,
  config: PendingWritesConfig,
) {
  function commit(
    path: string,
    method: "POST" | "PUT" | "PATCH" | "DELETE",
    body: Record<string, unknown>,
    success?: () => void | Promise<void>,
  ): Promise<Record<string, unknown> | undefined> | undefined {
    const own = io.session;
    if (own?.offline) {
      config.show(config.failure("offline_unavailable"));
      return;
    }
    if (!own || io.accessing || io.pending || io.busy || !config.canCommit()) {
      return;
    }
    io.pending = {
      path,
      method,
      body: structuredClone(body),
      generation: own.generation,
      own,
      success,
      durable: false,
    };
    return sendPending();
  }

  async function sendPending(): Promise<Record<string, unknown> | undefined> {
    const item = io.pending;
    if (!item || io.busy || io.accessing || io.session !== item.own) return;
    const own = item.own;
    if (own.offline) {
      config.show(config.failure("offline_pending_requires_connection"));
      return;
    }
    io.busy = true;
    item.phase = "sending";
    io.writeProgress = "正在保存";
    io.lock();
    let sending = true;
    function unlock() {
      sending = false;
      if (own === io.session) {
        io.busy = false;
        io.writeProgress = "";
        io.lock();
      }
    }
    async function clear(): Promise<boolean> {
      if (own !== io.session) return false;
      await access.updateState((saved) => ({ ...saved, pending: null }), own.clientId);
      if (own !== io.session) return false;
      io.pending = null;
      return true;
    }
    try {
      if (item.generation !== own.generation) {
        try {
          await access.invalidateLocal("sync_generation_mismatch");
        } finally {
          config.disconnect(config.failure("sync_generation_mismatch"));
        }
        return;
      }
      if (!item.durable) {
        const { path, method, body, generation } = item;
        await access.save({ pending: { path, method, body, generation } }, own.clientId);
        item.durable = true;
      }
      if (own !== io.session) return;
      if (!item.result) {
        try {
          const result = await io.api<Record<string, unknown>>(
            item.path,
            item.method,
            item.body,
            own,
          );
          const receiptOk = await config.validReceipt(item, result);
          if (!receiptOk) throw config.failure("invalid_write_receipt");
          item.result = result;
        } catch (error) {
          const hubError = error as HubError;
          if (knownRejection(hubError) && (await clear())) {
            config.rejected(hubError, item);
            return;
          }
          throw error;
        }
      }
      const result = item.result;
      if (!(await clear())) return;
      if (config.settle) {
        await config.settle(result, item);
        return result;
      }
      if (io.refreshCache) {
        io.refreshCache();
        unlock();
        await config.confirmed(result, item, () => io.refresh?.({ sync: false }));
        return result;
      }
      let synced = false;
      try {
        io.writeProgress = "正在同步";
        io.lock();
        await io.sync?.();
        synced = !!io.sync && !own.offline;
      } catch (error) {
        if (!isNetworkFailure(error)) config.show(error as HubError);
      }
      if (own !== io.session) return result;
      unlock();
      await config.confirmed(result, item, () => io.refresh?.({ sync: !synced }));
      return result;
    } catch (error) {
      if (own === io.session) {
        if (!item.durable) io.pending = null;
        config.show(error as HubError, item);
      }
    } finally {
      item.phase = null;
      if (sending) unlock();
    }
    return undefined;
  }

  return { commit, sendPending };
}
