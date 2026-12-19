import { cacheableView, cachedView, rememberView, isNetworkFailure, offlineChanged } from "./offline.js";
// Shared HTTP and durable request mechanics. Each page still owns its write lock and UI.
function isObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function validVersionReceipt(data, field, expectedId, baseVersion) {
  const snapshot = data[field];
  return Number.isSafeInteger(data.sequence) && data.sequence > 0
    && isObject(snapshot) && snapshot.id === expectedId
    && Number.isSafeInteger(snapshot.version) && snapshot.version === baseVersion + 1;
}

export function validConflictReceipt(item, data, prefix = "sync") {
  const [, area, target, conflictId, action] = item.path.split("/");
  if (area !== prefix || target !== "conflicts"
      || data.conflict_id !== conflictId || data.decision_id !== item.body?.decision_id) return false;
  return action === "decision" ? data.saved === true : action === "apply" && isObject(data.result);
}

function checkEntry(response, failure) {
  if (response.status === 404 && response.headers.get("x-entry-state") === "denied") {
    window.location.replace("/");
    throw failure("unauthorized", 401);
  }
}

export async function requestJSON(path, { method, headers, body, signal }, failure) {
  let response, data;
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
  } catch (_) {
    throw failure(signal?.aborted ? "cancelled" : "network");
  }
  if (signal?.aborted) throw failure("cancelled");
  checkEntry(response, failure);
  // An HTTP authentication rejection is definitive, even when a proxy replaced its JSON body.
  if (response.status === 401) throw failure("unauthorized", 401);
  try { data = await response.json(); }
  catch (_) { throw failure(signal?.aborted ? "cancelled" : "invalid_response", response.status); }
  if (!isObject(data)) throw failure("invalid_response", response.status);
  if (!response.ok) {
    if (typeof data.error !== "string") throw failure("invalid_response", response.status);
    throw Object.assign(failure(data.error, response.status), { data });
  }
  return data;
}

async function syncFailure(io, access, own, disconnect, error) {
  if (["unauthorized", "sync_generation_mismatch", "sync_protocol_upgrade_required", "module_sync_protocol_upgrade_required", "client_context_unavailable"].includes(error.code)) {
    io.beforeLogout?.();
    try { await access.invalidateLocal(error.code); }
    finally { if (own === io.session) disconnect(error); }
  } else if (error.code === "baseline_required") {
    own.baseline = true;
    io.lock();
  }
}

export function createSyncApi(io, access, failure, disconnect, { offline } = {}) {
  return async (path, method = "GET", body, own = io.session, discovery = false) => {
    if (!own || own !== io.session) throw failure("cancelled");
    try {
      await access.assertAccess();
      if (own !== io.session) throw failure("cancelled");
      if (own.offline) return await cachedView(access, own, path, method, body, failure, offline);
      const headers = access.headers(own.clientId);
      if (!discovery) {
        headers["X-Personal-Hub-Generation"] = own.generation;
        headers["X-Personal-Hub-Sync-Protocol"] = "16";
      }
      if (body !== undefined) headers["Content-Type"] = "application/json";
      const data = await requestJSON(path, { method, headers, body, signal: own.controller.signal }, failure);
      if (own !== io.session) throw failure("cancelled");
      if (!discovery) void rememberView(access, own, path, method, body, data, offline, () => own === io.session);
      return data;
    } catch (error) {
      if (own !== io.session) throw failure("cancelled");
      if (isNetworkFailure(error) && !discovery && cacheableView(path, method, offline)) {
        offlineChanged(own, true);
        try { return await cachedView(access, own, path, method, body, failure, offline); }
        catch (cachedError) { error = cachedError; }
      }
      await syncFailure(io, access, own, disconnect, error);
      throw error;
    }
  };
}

// XHR is used for uploads because the browser reports bytes sent by that API.
function uploadWithProgress(url, { headers, body, signal, progress }, failure) {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest(), abort = () => xhr.abort();
    function finish(callback, value) {
      signal.removeEventListener("abort", abort);
      callback(value);
    }
    xhr.open("POST", url.href);
    for (const [name, value] of Object.entries(headers)) xhr.setRequestHeader(name, value);
    xhr.upload.onprogress = ({ loaded, total, lengthComputable }) => {
      if (!signal.aborted && lengthComputable) progress(loaded, total);
    };
    xhr.onload = () => {
      if (xhr.responseURL !== url.href || !xhr.status) return finish(reject, failure("network"));
      finish(resolve, new Response(xhr.responseText || null, { status: xhr.status }));
    };
    xhr.onabort = () => finish(reject, failure("cancelled"));
    xhr.onerror = () => finish(reject, failure("network"));
    if (signal.aborted) return finish(reject, failure("cancelled"));
    signal.addEventListener("abort", abort, { once: true });
    try { xhr.send(body); } catch (_) { finish(reject, failure("network")); }
  });
}

export function createBinaryApi(io, access, failure, disconnect, fallback) {
  return async (path, { method = "GET", body, progress } = {}) => {
    const own = io.session;
    if (!own || own.offline) throw failure("offline_unavailable");
    if (own.baseline || own.syncIncomplete) throw failure("baseline_required");
    const url = new URL(path, location.origin), signal = own.controller.signal;
    if (url.origin !== location.origin || url.username || url.password) throw failure("invalid_binary_path");
    try {
      await access.assertAccess();
      if (own !== io.session || signal.aborted) throw failure("cancelled");
      const headers = {
        ...access.headers(own.clientId),
        "X-Personal-Hub-Generation": own.generation,
        "X-Personal-Hub-Sync-Protocol": "16",
      };
      if (body !== undefined) headers["Content-Type"] = "application/octet-stream";
      const options = { method, headers, body, signal, credentials: "same-origin",
        redirect: "error", mode: "same-origin", cache: "no-store" };
      let response;
      try {
        response = progress && method === "POST"
          ? await uploadWithProgress(url, { ...options, progress }, failure) : await fetch(url, options);
      } catch (_) {
        throw failure(signal.aborted ? "cancelled" : "network");
      }
      if (own !== io.session || signal.aborted) throw failure("cancelled");
      checkEntry(response, failure);
      if (response.status === 401) throw failure("unauthorized", 401);
      if (!response.ok) {
        const value = await response.json().catch(() => null);
        throw failure(typeof value?.error === "string" ? value.error : fallback, response.status);
      }
      return response;
    } catch (error) {
      if (own !== io.session || signal.aborted) throw failure("cancelled");
      await syncFailure(io, access, own, disconnect, error);
      throw error;
    }
  };
}

function knownRejection(error) {
  // A pre-dispatch recovery gate says nothing about an earlier lost result.
  // Neither a proxy's non-JSON 4xx nor an upgrade/baseline gate may settle it.
  const recoveryGate = typeof error.code === "string" &&
    (error.code.startsWith("sync_") || error.code.startsWith("module_sync_") ||
      ["baseline_required", "client_context_unavailable", "conflict_generation_mismatch"].includes(error.code));
  return !recoveryGate && error.status >= 400 && error.status < 500 && ![401, 408, 429].includes(error.status)
    && typeof error.data?.error === "string" && error.data.error === error.code;
}

export function writeResultUnknown(io) {
  return !!io.pending && io.pending.phase !== "sending" && !io.pending.result;
}

export function createPendingWrites(io, access, { failure, canCommit, confirmed, settle, rejected, show, disconnect, validReceipt }) {
  function commit(path, method, body, success, draft = {}) {
    const own = io.session;
    if (own?.offline) { show(failure("offline_save_draft")); return; }
    if (!own || own.baseline || own.syncing || io.accessing || io.pending || io.busy || !canCommit()) return;
    io.pending = {
      path, method, body: structuredClone(body), generation: own.generation,
      own, success, durable: false,
      ...(typeof draft?.draftId === "string" && Number.isSafeInteger(draft.draftRevision)
        ? { draftId: draft.draftId, draftRevision: draft.draftRevision } : {}),
    };
    return sendPending();
  }

  async function sendPending() {
    const item = io.pending;
    if (!item || io.busy || io.accessing || io.session !== item.own) return;
    const own = item.own;
    if (own.offline) { show(failure("offline_pending_requires_connection")); return; }
    // Acquire the page's existing lock before the first await, including IndexedDB.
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
    async function clear(confirmed = false) {
      if (own !== io.session) return false;
      await access.updateState((saved) => ({ ...saved, pending: null,
        drafts: confirmed && item.draftId ? saved.drafts.filter((draft) => draft.id !== item.draftId || draft.revision !== item.draftRevision) : saved.drafts,
      }), own.clientId);
      if (own !== io.session) return false;
      io.pending = null;
      return true;
    }
    try {
      if (item.generation !== own.generation) {
        try { await access.invalidateLocal("sync_generation_mismatch"); }
        finally { disconnect(failure("sync_generation_mismatch")); }
        return;
      }
      if (!item.durable) {
        const { path, method, body, generation, draftId, draftRevision } = item;
        await access.save({ pending: { path, method, body, generation,
          ...(draftId ? { draftId, draftRevision } : {}),
        } }, own.clientId);
        item.durable = true;
      }
      if (own !== io.session) return;
      if (!item.result) {
        try {
          const result = await io.api(item.path, item.method, item.body, own);
          const [, area, target] = item.path.split("/");
          const receiptOk = area === "sync" && target === "conflicts"
            ? validConflictReceipt(item, result, "sync")
            : typeof validReceipt === "function" && await validReceipt(item, result);
          if (!receiptOk) throw failure("invalid_write_receipt");
          item.result = result;
        } catch (error) {
          if (knownRejection(error) && await clear()) rejected(error, item);
          throw error;
        }
      }
      const result = item.result;
      if (!await clear(true)) return;
      if (settle) {
        await settle(result, item);
        return result;
      }
      let synced = false;
      try {
        io.writeProgress = "正在同步";
        io.lock();
        await io.sync?.();
        synced = !!io.sync && !own.offline && !own.syncIncomplete;
      } catch (error) { if (!isNetworkFailure(error)) show(error); }
      if (own !== io.session) return result;
      unlock();
      await confirmed(result, item, () => io.refresh({ sync: !synced }));
      window.dispatchEvent(new CustomEvent("personal-hub-drafts-change"));
      return result;
    } catch (error) {
      if (own === io.session) {
        if (!item.durable) io.pending = null;
        show(error, item);
      }
    } finally {
      item.phase = null;
      if (sending) unlock();
    }
  }
  return { commit, sendPending };
}
