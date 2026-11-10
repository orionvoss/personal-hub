// Shared HTTP and durable request mechanics. Each page still owns its write lock and UI.
function isObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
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
    data = await response.json();
  } catch (_) {
    throw failure(signal?.aborted ? "cancelled" : "network");
  }
  if (signal?.aborted) throw failure("cancelled");
  if (!isObject(data)) throw failure("network");
  if (!response.ok) {
    if (typeof data.error !== "string") throw failure("network");
    throw Object.assign(failure(data.error, response.status), { data });
  }
  return data;
}

export function createSyncApi(io, access, failure, disconnect) {
  return async (path, method = "GET", body, own = io.session, discovery = false) => {
    if (!own || own !== io.session) throw failure("cancelled");
    const headers = access.headers(own.clientId);
    if (!discovery) {
      headers["X-Personal-Hub-Generation"] = own.generation;
      headers["X-Personal-Hub-Sync-Protocol"] = "11";
    }
    if (body !== undefined) headers["Content-Type"] = "application/json";
    try {
      const data = await requestJSON(path, { method, headers, body, signal: own.controller.signal }, failure);
      if (own !== io.session) throw failure("cancelled");
      return data;
    } catch (error) {
      if (own !== io.session) throw failure("cancelled");
      if (["unauthorized", "sync_generation_mismatch", "sync_protocol_upgrade_required"].includes(error.code)) {
        disconnect(error);
      } else if (error.code === "baseline_required") {
        own.baseline = true;
        io.lock();
      }
      throw error;
    }
  };
}

async function validReceipt(item, data) {
  const [, area, target, conflictId, action] = item.path.split("/");
  const body = item.body;
  if (area === "sync" && target === "conflicts") {
    if (data.conflict_id !== conflictId || data.decision_id !== body.decision_id) return false;
    return action === "decision" ? data.saved === true : action === "apply" && isObject(data.result);
  }
  if (area === "todo-series" && conflictId === "occurrences" && item.path.endsWith("/materialize")) {
    const todo = data.todo;
    const input = new TextEncoder().encode("personal-hub:todo-occurrence:v1\0" + target + "\0" + action);
    const id = [...new Uint8Array(await crypto.subtle.digest("SHA-256", input))].map((b) => b.toString(16).padStart(2,"0")).join("");
    return isObject(todo) && todo.id === id
      && todo.source?.series_id === target && todo.source?.nominal_date === action
      && Number.isSafeInteger(todo.version) && todo.version > 0
      && (data.existing === true ? body.action === "open" && data.sequence === null
        : todo.version === 1 && todo.source.series_version === body.series_version && !todo.deleted
          && todo.completed === (body.action === "complete") && Boolean(todo.skipped) === (body.action === "skip")
          && (body.action !== "complete" || typeof todo.completed_at === "string" && Date.parse(todo.completed_at) === Date.parse(body.completed_at))
          && Number.isSafeInteger(data.sequence) && data.sequence > 0);
  }
  const field = { projects: "project", todos: "todo", events: "event", "event-series": "series", "todo-series": "todo_series", finance: "finance" }[area];
  if (field === "finance" && data.unchanged === true) {
    return ["adjust", "end_bill"].includes(body.operation.type)
      && data.finance === null && data.sequence === null
      && Number.isSafeInteger(data.reference_sequence);
  }
  const snapshot = data[field];
  return Number.isSafeInteger(data.sequence) && data.sequence > 0
    && isObject(snapshot) && snapshot.id === (body.id ?? target)
    && Number.isSafeInteger(snapshot.version) && snapshot.version === body.base_version + 1;
}

function knownRejection(error) {
  return error.status >= 400 && error.status < 500 && ![401, 408, 429].includes(error.status);
}

export function createPendingWrites(io, access, { failure, canCommit, confirmed, rejected, show, disconnect }) {
  function commit(path, method, body, success) {
    const own = io.session;
    if (!own || own.baseline || io.accessing || io.pending || io.busy || !canCommit()) return;
    io.pending = {
      path, method, body: structuredClone(body), generation: own.generation,
      own, success, durable: false,
    };
    return sendPending();
  }

  async function sendPending() {
    const item = io.pending;
    if (!item || io.busy || io.accessing || io.session !== item.own) return;
    const own = item.own;
    // Acquire the page's existing lock before the first await, including IndexedDB.
    io.busy = true;
    io.lock();
    let sending = true;
    function unlock() {
      sending = false;
      if (own === io.session) {
        io.busy = false;
        io.lock();
      }
    }
    async function clear() {
      if (own !== io.session) return false;
      await access.save({ pending: null }, own.clientId);
      if (own !== io.session) return false;
      io.pending = null;
      return true;
    }
    try {
      if (item.generation !== own.generation) {
        disconnect(failure("sync_generation_mismatch"));
        return;
      }
      if (!item.durable) {
        const { path, method, body, generation } = item;
        await access.save({ pending: { path, method, body, generation } }, own.clientId);
        item.durable = true;
      }
      if (own !== io.session) return;
      let result;
      try {
        result = await io.api(item.path, item.method, item.body, own);
        if (!await validReceipt(item, result)) throw failure("invalid_write_receipt");
      } catch (error) {
        if (knownRejection(error) && await clear()) rejected(error, item);
        throw error;
      }
      if (!await clear()) return;
      unlock();
      await confirmed(result, item);
      return result;
    } catch (error) {
      if (own === io.session) show(error);
    } finally {
      if (sending) unlock();
    }
  }
  return { commit, sendPending };
}
