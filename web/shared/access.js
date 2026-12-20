// Cookie access is shared across pages. Each page holds one durable sync context.
import { deriveLoginKeys } from "/assets/shared/hub-key.js";
import { readPreference, saveDisplayZone } from "/assets/shared/preferences.js";
import { $ } from "/assets/shared/dom.js";
import { requestJSON, writeResultUnknown } from "/assets/shared/requests.js";
import { isNetworkFailure } from "/assets/shared/offline.js";

const gateKey = "shared:access-gate";
const areaInvalid = (saved) => saved.localAccess === false
  && ["sync_generation_mismatch", "sync_protocol_upgrade_required"].includes(saved.invalidReason);

function freshState() {
  return { format: 2, client: null, generation: null, cursor: 0, snapshots: [], pending: null, drafts: [], views: [] };
}

function validClient(client) {
  return typeof client?.id === "string" && /^[\w-]{1,64}$/.test(client.id)
    && typeof client.secret === "string" && /^[0-9a-f]{64}$/.test(client.secret);
}

function authFailure(code, status = 0) {
  const text = code === "invalid_access_key"
    ? "登录失败。请核对访问密钥后重试。"
    : status === 401
    ? "登录已失效。请粘贴访问密钥。"
    : status === 429
      ? "登录尝试过多，请稍后再试。"
      : "无法接入：" + code;
  return Object.assign(new Error(text), { status, code });
}

const grantKey = "shared:vault-grant";
const leaseKey = "personal-hub-vault-lease";

export function vaultIdleMinutes() {
  const value = Number(readPreference("vault-idle-minutes", 0));
  return [5, 15, 30, 60].includes(value) ? value : 0;
}

function vaultBinding(own) {
  const header = own.state.get("vault:vault-header");
  return {
    device: JSON.stringify([own.clientId, own.generation]),
    header: header && JSON.stringify([header.version, header.data.vault_id, header.data.key_id]),
  };
}

export function createAccess(area) {
  let csrf = null, state = null, release = null, held = false, loading = null, closing = false, writing = 0;
  let blocked = false, blockedHandler = null;
  let updates = Promise.resolve();
  let splitMailBodies = null;
  const channel = typeof BroadcastChannel === "function" ? new BroadcastChannel("personal-hub-access") : null;
  function notifyBlocked() {
    leaseId = null;
    try { localStorage.removeItem(leaseKey); } catch { /* The gate also deletes the IndexedDB grant. */ }
    blocked = true; csrf = null; blockedHandler?.();
  }
  if (channel) channel.onmessage = (event) => {
    if (event.data?.type === "vault-lock") { onVaultLock?.(); return; }
    if (event.data?.type !== "blocked") return;
    readGate().then((gate) => {
      if (!gate.blocked) return;
      notifyBlocked();
      // The first notification locks immediately. Wait for the server before navigating.
      if (!gate.logoutPending && blockedHandler) window.location.replace("/login");
    }).catch(() => notifyBlocked());
  };

  const ready = new Promise((resolve, reject) => {
    if (!navigator.locks) return reject(new Error("浏览器需要支持 Web Locks，才能安全保存待确认操作。"));
    navigator.locks.request("personal-hub-" + area, { ifAvailable: true, mode: area === "entry" || area === "vault" ? "shared" : "exclusive" }, async (lock) => {
      if (!lock) return reject(new Error("此页面已在其他标签使用。请回到该标签，或先关闭它。"));
      held = true;
      resolve();
      await new Promise((done) => { release = done; });
    }).catch(reject);
  });
  ready.catch(() => {});
  window.addEventListener("beforeunload", (event) => {
    if (writing) { event.preventDefault(); event.returnValue = ""; }
  });
  window.addEventListener("pagehide", () => {
    if (document.documentElement) document.documentElement.hidden = true;
    closing = true;
    // Keep the context lock until already queued writes finish; a new page must not race them.
    updates.finally(() => { held = false; channel?.close(); release?.(); });
  }, { once: true });
  window.addEventListener("pageshow", (event) => { if (event.persisted) window.location.reload(); });

  const db = new Promise((resolve, reject) => {
    const request = indexedDB.open("personal-hub-client-v24", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("contexts");
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(new Error("无法打开本地同步状态；请勿清空待确认操作后重试。"));
  });
  db.catch(() => {});

  async function transaction(mode, operate, signal) {
    const database = await db;
    if (signal?.aborted) throw authFailure("cancelled");
    if (mode === "readwrite" && !held) throw authFailure("cancelled");
    return new Promise((resolve, reject) => {
      const tx = database.transaction("contexts", mode, { durability: "strict" });
      const result = operate(tx.objectStore("contexts"));
      const abort = () => { try { tx.abort(); } catch {} };
      signal?.addEventListener("abort", abort, { once: true });
      tx.oncomplete = () => {
        signal?.removeEventListener("abort", abort);
        try { resolve(result?.()); } catch (error) { reject(error); }
      };
      tx.onabort = () => {
        signal?.removeEventListener("abort", abort);
        reject(signal?.aborted ? authFailure("cancelled") : new Error("无法完成本地同步状态操作。请保留此页面并重试。"));
      };
    });
  }

  // This separate record is shared by every module; snapshots and drafts remain in their own contexts.
  async function gateTransaction(change) {
    await ready;
    return transaction(change ? "readwrite" : "readonly", (store) => {
      let result, error;
      const request = store.get(gateKey);
      function finish(gate) {
        try {
          if (gate.format !== 1 || typeof gate.blocked !== "boolean" || typeof gate.logoutPending !== "boolean"
              || !Number.isSafeInteger(gate.revision) || gate.revision < 0) throw new Error("本机访问状态损坏，已停止接入。");
          result = change ? change(gate) : gate;
          if (change && (result.blocked || gate.blocked)) store.delete(grantKey);
          if (change) store.put(result, gateKey);
        } catch (cause) { error = cause; }
      }
      request.onsuccess = () => {
        if (request.result !== undefined) { finish(request.result); return; }
        // One-time compatibility with module-scoped exits made by an older cached page.
        const keys = store.getAllKeys(), values = store.getAll();
        values.onsuccess = () => {
          const contexts = values.result.filter((_, index) => !String(keys.result[index]).includes(":"));
          finish({ format: 1, revision: 0,
            blocked: contexts.some((saved) => saved.logoutPending || saved.localAccess === false && !areaInvalid(saved)),
            logoutPending: contexts.some((saved) => saved.logoutPending === true) });
        };
      };
      return () => { if (error) throw error; return result; };
    });
  }
  async function readGate() {
    const gate = await gateTransaction();
    // Persist the compatibility result once; ordinary permission checks then read only this tiny record.
    return gate.revision ? gate : updateGate((current) => current.revision ? current : { ...current, revision: 1 });
  }
  const updateGate = (change) => enqueueWrite(() => gateTransaction(change));
  const ownerAccess = (action) => navigator.locks.request("personal-hub-owner-access", async () => {
    await ready; if (closing) throw authFailure("cancelled"); return action();
  });
  async function blockGate(logoutPending) {
    const gate = await updateGate((current) => ({ ...current, blocked: true,
      logoutPending: current.logoutPending || logoutPending, revision: current.revision + 1 }));
    notifyBlocked(); channel?.postMessage({ type: "blocked" }); return gate;
  }
  async function assertAccess() {
    const gate = await readGate(); blocked = gate.blocked;
    if (blocked) { notifyBlocked(); throw authFailure("unauthorized", 401); }
  }

  async function load() {
    await ready;
    if (!held) throw new Error("页面同步上下文已关闭，请刷新。");
    if (!state) {
      if (!loading) loading = transaction("readonly", (store) => {
          const request = store.get(area);
          return () => request.result;
        }).then((saved) => {
          state = saved ?? freshState();
          if (state.format === 1) state = { ...state, format: 2, drafts: [], views: [] };
        }).finally(() => { loading = null; });
      await loading;
    }
    const pending = state.pending;
    if (state.format !== 2 || !Number.isSafeInteger(state.cursor) || state.cursor < 0
        || !Array.isArray(state.snapshots) || (state.client !== null && !validClient(state.client))
        || !Array.isArray(state.drafts) || !Array.isArray(state.views)
        || (state.baselinePending !== undefined && typeof state.baselinePending !== "boolean")
        || (state.cursor > 0 && !state.snapshots.length)
        || (pending !== null && (!state.client || typeof pending?.path !== "string"
          || !pending.path.startsWith("/") || !["POST", "PUT", "DELETE"].includes(pending.method)
          || typeof pending.generation !== "string" || !pending.body || typeof pending.body !== "object"))) {
      throw new Error("本地同步状态损坏。请恢复原状态或核对未确认操作，不能猜测继续。");
    }
    return state;
  }

  function enqueueWrite(action, background = false) {
    if (closing) return Promise.reject(authFailure("cancelled"));
    if (!background) writing++;
    const task = updates.then(() => {
      if (background && closing) throw authFailure("cancelled");
      return action();
    });
    updates = task.catch(() => {}).finally(() => { if (!background) writing--; });
    return task;
  }
  function updateState(change, clientId) {
    return enqueueWrite(async () => {
      const saved = await load();
      if (clientId !== undefined && saved.client?.id !== clientId) throw authFailure("cancelled");
      let next = typeof change === "function" ? change(saved) : { ...saved, ...change };
      const retireLegacyBodies = splitMailBodies && next.mailDetails === splitMailBodies.legacy
        && next.client?.id === splitMailBodies.clientId && next.generation === splitMailBodies.generation;
      if (retireLegacyBodies) {
        next = { ...next };
        delete next.mailDetails;
      }
      await transaction("readwrite", (store) => {
        if (area !== "vault") { store.put(next, area); return; }
        // Multiple vault tabs may read together. Never overwrite a newer draft or pending write.
        const request = store.get(area);
        let stale = false;
        request.onsuccess = () => {
          if (request.result?.revision !== saved.revision || request.result?.client?.id !== saved.client?.id) {
            stale = true;
            return;
          }
          next = { ...next, revision: (saved.revision || 0) + 1 };
          store.put(next, area);
        };
        return () => { if (stale) throw new Error("另一标签页已更新密码库，请刷新后再操作。"); };
      });
      state = next;
      if (retireLegacyBodies) splitMailBodies = null;
      return state;
    });
  }

  const cacheKeys = { views: area + ":view-cache", mailDetails: area + ":mail-body-cache" };
  function checkCacheOwner(saved, own) {
    if (closing || blocked || own.controller.signal.aborted || saved.client?.id !== own.clientId
        || saved.generation !== own.generation || saved.localAccess === false) throw authFailure("cancelled");
  }
  async function loadCache(kind, own) {
    if (kind === "mailDetails" && area !== "mail") return [];
    const saved = await load();
    checkCacheOwner(saved, own);
    const record = await transaction("readonly", (store) => {
      const request = store.get(cacheKeys[kind]);
      return () => request.result;
    }, own.controller.signal);
    checkCacheOwner(state, own);
    if (record?.clientId === own.clientId && record.generation === own.generation && Array.isArray(record[kind]))
      return record[kind];
    // The previous build kept mail bodies and view entries in the context.
    return Array.isArray(saved[kind]) ? saved[kind] : [];
  }
  function updateCache(kind, own, isCurrent, change) {
    return enqueueWrite(async () => {
      if (!isCurrent()) return;
      const entries = await loadCache(kind, own), next = change(entries);
      checkCacheOwner(state, own);
      if (!isCurrent() || next === entries) return;
      await transaction("readwrite", (store) => {
        store.put({ clientId: own.clientId, generation: own.generation, [kind]: next }, cacheKeys[kind]);
      }, own.controller.signal);
      // Retire an embedded legacy copy on the next durable write that was
      // already needed. The independent cache is committed before this flag.
      if (kind === "mailDetails" && Array.isArray(state.mailDetails))
        splitMailBodies = { clientId: own.clientId, generation: own.generation, legacy: state.mailDetails };
    }, true);
  }

  function raw(path, method = "GET", body, client) {
    const headers = client ? { "X-Personal-Hub-Client": client.id, "X-Personal-Hub-Client-Proof": client.secret } : {};
    if (csrf) headers["X-Personal-Hub-CSRF"] = csrf;
    if (path === "/auth/login") headers["X-Personal-Hub-Login"] = "1";
    if (body !== undefined) headers["Content-Type"] = "application/json";
    return requestJSON(path, { method, headers, body }, (code, status) =>
      authFailure(path === "/auth/login" && status === 401 ? "invalid_access_key" : code, status));
  }

  function useSessionProof(session) {
    if (session.authenticated !== true || !session.csrf || typeof session.csrf !== "string") throw authFailure("invalid_session_response");
    csrf = session.csrf;
    saveDisplayZone(session.time_zone);
  }

  async function sessionProof() {
    useSessionProof(await raw("/auth/session"));
  }

  async function restoreUnlocked({ allowOffline = true, sessionVerified = false, loginClient } = {}) {
    let saved = await load();
    const gate = await readGate(); blocked = gate.blocked;
    if (gate.blocked) {
      notifyBlocked();
      if (gate.logoutPending) await finishLogout();
      throw authFailure("unauthorized", 401);
    }
    if (saved.localAccess === false && !areaInvalid(saved))
      saved = await updateState((current) => ({ ...current, localAccess: true, logoutPending: false, invalidReason: null }));
    try {
      if (validClient(saved.client) && /^[0-9a-f]{64}$/.test(saved.generation)) {
        // Discovery with the stored proof authenticates the cookie and this page's client in one request.
        // An absent client after server recovery can still use the registration path below.
        let proof;
        try { proof = await raw("/auth/session", "GET", undefined, saved.client); }
        catch (error) {
          if (error.status !== 401) throw error;
          // A replacement client must not inherit a rejected device's unlock grant.
          if (area === "vault") await lockVault();
        }
        if (proof) {
          useSessionProof(proof);
          if ((await readGate()).blocked) throw authFailure("unauthorized", 401);
          return { ...await load(), checkedDevice: { ...proof.device, sync_protocol: proof.sync_protocol,
            high_watermark: proof.high_watermark }, requireOnline: !allowOffline };
        }
      }
      if (!sessionVerified) await sessionProof();
      // Only a new context may adopt the client just registered by this login.
      const client = !saved.client && validClient(loginClient)
        ? loginClient : (await raw("/auth/client", "POST", saved.client)).client;
      if (!validClient(client) || (saved.client && (saved.client.id !== client.id || saved.client.secret !== client.secret))) {
        throw new Error("同步身份发生变化，已停止接入。");
      }
      if (!saved.client) await updateState((current) => ({ ...current, client }));
      if ((await readGate()).blocked) throw authFailure("unauthorized", 401);
      return { ...state, requireOnline: !allowOffline };
    } catch (error) {
      if (error.status === 401) await invalidateLocal(error.code);
      if (allowOffline && isNetworkFailure(error) && !(await readGate()).blocked && saved.localAccess !== false && validClient(saved.client)
          && /^[0-9a-f]{64}$/.test(saved.generation)) return { ...saved, offline: true };
      throw error;
    }
  }
  const restore = (options) => ownerAccess(() => restoreUnlocked(options));

  // A fresh server proof is required on every activation. The lease contains
  // only a random revocation marker and deadlines, never key material.
  let leaseId, onVaultLock;
  function readLease() {
    try { return JSON.parse(localStorage.getItem(leaseKey)); }
    catch { return null; }
  }
  function updateLease(hiddenUntil = 0, deadline) {
    const lease = readLease();
    if (!leaseId || lease?.id !== leaseId) return;
    const minutes = vaultIdleMinutes();
    lease.until = minutes ? (deadline ?? Date.now() + minutes * 60000) : 0;
    lease.hiddenUntil = hiddenUntil;
    try { localStorage.setItem(leaseKey, JSON.stringify(lease)); }
    catch { void lockVault().catch(() => onVaultLock?.()); }
  }
  function lockVault() {
    leaseId = null;
    try { localStorage.removeItem(leaseKey); } catch { /* deletion below remains authoritative */ }
    channel?.postMessage({ type: "vault-lock" });
    return enqueueWrite(() => transaction("readwrite", (store) => { store.delete(grantKey); }));
  }
  window.addEventListener("storage", (event) => {
    if (event.key === leaseKey && leaseId && readLease()?.id !== leaseId) onVaultLock?.();
  });
  async function sessionTag() {
    const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(csrf));
    return Array.from(new Uint8Array(digest), (n) => n.toString(16).padStart(2, "0")).join("");
  }
  async function rememberVaultKey(key, own, stillValid = () => true) {
    if (!csrf || blocked || closing || own?.offline) return;
    const session = csrf, tag = await sessionTag(), id = crypto.randomUUID();
    if (session !== csrf || blocked || closing || own?.controller.signal.aborted || !stillValid()) return;
    try {
      localStorage.setItem(leaseKey, JSON.stringify({ id }));
      leaseId = id;
      updateLease();
      await enqueueWrite(() => transaction("readwrite", (store) => {
        if (stillValid() && !blocked && csrf === session && readLease()?.id === id)
          store.put({ id, tag, key, binding: own && vaultBinding(own) }, grantKey);
      }));
    } catch {
      // CryptoKey cloning/storage is optional. The current page can still unlock manually.
      leaseId = null;
      return false;
    }
    return true;
  }
  async function takeVaultKey(own) {
    if (area !== "vault" || own.offline || own.syncIncomplete || !csrf || blocked || closing) return;
    const session = csrf, tag = await sessionTag(), binding = vaultBinding(own);
    const grant = await transaction("readwrite", (store) => {
      const request = store.get(grantKey);
      let result;
      request.onsuccess = () => {
        const saved = request.result, lease = readLease();
        if (!saved || saved.tag !== tag || saved.id !== lease?.id || saved.key?.extractable !== false ||
            (saved.binding && saved.binding.device !== binding.device) ||
            (saved.binding?.header && saved.binding.header !== binding.header)) return;
        if ((lease.until && Date.now() >= lease.until) || (lease.hiddenUntil && Date.now() >= lease.hiddenUntil)) {
          store.delete(grantKey);
          return;
        }
        if (!saved.binding || (!saved.binding.header && binding.header)) store.put({ ...saved, binding }, grantKey);
        result = saved;
      };
      return () => result;
    });
    if (!grant || closing || blocked || session !== csrf || readLease()?.id !== grant.id) return;
    leaseId = grant.id;
    updateLease();
    return grant.key;
  }

  async function login(key) {
    return ownerAccess(async () => {
      if (area !== "entry") await load();
      if ((await readGate()).logoutPending) await finishLogout();
      const before = await readGate();
      const { authKey, vaultKey } = await deriveLoginKeys(key);
      key = "";
      let session;
      try {
        session = await raw("/auth/login", "POST", { auth_key: authKey });
        useSessionProof(session);
      }
      catch (error) { if (error.status === 401) await blockGate(false); throw error; }
      await updateGate((current) => {
        if (current.revision !== before.revision) throw authFailure("cancelled");
        return { ...current, blocked: false, logoutPending: false, revision: current.revision + 1 };
      });
      blocked = false;
      await rememberVaultKey(vaultKey);
      if (area === "entry") return;
      const saved = await restoreUnlocked({ sessionVerified: true, loginClient: session.client });
      if (closing || saved.offline || csrf !== session.csrf) return { saved };
      // Pass direct login material separately. It must never become part of a saved context.
      if (area === "vault") return { saved, vaultKey };
      return { saved };
    });
  }

  async function finishLogout() {
    try { await sessionProof(); await raw("/auth/logout", "POST", {}); }
    catch (error) { if (error.status !== 401) throw error; }
    csrf = null;
    await updateGate((current) => ({ ...current, blocked: true, logoutPending: false, revision: current.revision + 1 }));
    channel?.postMessage({ type: "blocked" });
  }

  async function save(values, clientId) {
    return updateState(values, clientId);
  }

  function headers(clientId) {
    if (blocked) throw authFailure("unauthorized", 401);
    if (!csrf || !state?.client || state.client.id !== clientId) throw authFailure("cancelled");
    return {
      "X-Personal-Hub-CSRF": csrf,
      "X-Personal-Hub-Client": state.client.id,
      "X-Personal-Hub-Client-Proof": state.client.secret,
    };
  }

  async function logout() {
    await blockGate(true);
    if (globalThis.caches) await caches.open("personal-hub-signed-out").catch(() => {});
    return ownerAccess(async () => {
      try { await finishLogout(); return { remotePending: false }; }
      catch (_) { return { remotePending: true }; }
    });
  }

  async function invalidateLocal(reason) {
    csrf = null;
    if (["sync_generation_mismatch", "sync_protocol_upgrade_required"].includes(reason))
      await updateState((saved) => ({ ...saved, localAccess: false, invalidReason: reason }));
    else await blockGate(false);
  }

  async function reconnect() {
    return ownerAccess(async () => {
      await assertAccess();
      await sessionProof();
      await enqueueWrite(async () => {
        const saved = await load(), fresh = freshState();
        await transaction("readwrite", (store) => {
          store.put(saved, area + ":retained:" + (saved.client?.id || crypto.randomUUID()));
          store.put(fresh, area);
        });
        state = fresh;
        splitMailBodies = null;
      });
      return restoreUnlocked({ sessionVerified: true });
    });
  }

  async function exportRetained() {
    const gate = await readGate(); if (gate.blocked) throw authFailure("unauthorized", 401);
    await raw("/auth/session");
    const retained = await transaction("readonly", (store) => {
      const keys = store.getAllKeys(), values = store.getAll();
      return () => values.result.filter((_, index) => String(keys.result[index]).startsWith(area + ":retained:"));
    });
    const link = document.createElement("a");
    const url = URL.createObjectURL(new Blob([JSON.stringify({ format: 1, area, retained }, null, 2)], { type: "application/json" }));
    link.href = url;
    link.download = "personal-hub-" + area + "-retained.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  window.addEventListener("focus", () => { readGate().then((gate) => { if (gate.blocked) notifyBlocked(); }).catch(() => {}); });
  return { restore, login, save, updateState, load, loadCache, updateCache, headers, logout, invalidateLocal, reconnect, exportRetained,
    assertAccess, takeVaultKey, rememberVaultKey, lockVault, updateLease, onVaultLock: (handler) => { onVaultLock = handler; }, onBlocked: (handler) => { blockedHandler = handler; } };
}

export function bindAccessControls(io, access, activate, on, show) {
  io.access = access;
  io.writeResultUnknown = () => writeResultUnknown(io);
  const startOfflineShell = () =>
    import("/assets/shared/service-worker.js").then(({ registerOfflineShell }) => registerOfflineShell());
  if (document.readyState === "complete") startOfflineShell();
  else window.addEventListener("load", startOfflineShell, { once: true });
  import("/assets/shared/search.js").then(({ connectWorkspaceSearch }) => connectWorkspaceSearch(io));
  const originalLock = io.lock, originalDisconnect = io.disconnect;
  let restoring = true, publishedMode, publishedPending, progress;
  io.lock = (...args) => {
    const result = originalLock(...args), own = io.session, pending = io.writeResultUnknown();
    const mode = own?.offline ? "offline" : restoring || io.accessing ? "connecting"
      : own?.baseline ? "baseline" : own ? "online" : "signed-out";
    if (mode !== publishedMode || pending !== publishedPending) {
      publishedMode = mode; publishedPending = pending;
      document.dispatchEvent(new CustomEvent("personal-hub-access-state", { detail: { mode, pending } }));
    }
    const dialog = own && io.writeProgress && [...document.querySelectorAll("dialog[open]")].at(-1);
    if (dialog && !dialog.querySelector("#save-progress")) {
      if (!progress) {
        progress = document.createElement("p");
        progress.setAttribute("role", "status");
      }
      if (progress.parentElement !== dialog) dialog.append(progress);
      if (progress.textContent !== io.writeProgress) progress.textContent = io.writeProgress;
    } else if (progress?.isConnected) progress.remove();
    io.drafts?.refresh();
    return result;
  };
  io.disconnect = (...args) => {
    io.writeProgress = "";
    const result = originalDisconnect(...args);
    io.drafts?.refresh();
    return result;
  };
  access.onBlocked(() => { io.beforeLogout?.(); io.drafts?.autoSave(); io.disconnect(); });
  async function run(action, { connecting = false, silentUnauthorized = false } = {}) {
    if (io.accessing || io.busy) return;
    io.accessing = true;
    io.lock();
    try {
      await action();
    } catch (error) {
      const invalid = error.status === 401 || ["sync_generation_mismatch", "sync_protocol_upgrade_required"].includes(error.code);
      if (invalid) {
        io.beforeLogout?.();
        try { await access.invalidateLocal(error.code); }
        finally { io.disconnect(); }
      }
      else if (connecting) io.disconnect();
      if (!silentUnauthorized || error.status !== 401) show(error);
    } finally {
      io.accessing = false;
      io.lock();
    }
  }

  io.login = (key) => run(async () => {
    const { saved, vaultKey } = await access.login(key);
    await activate(saved, vaultKey);
  }, { connecting: true });
  on("login-form", "submit", (event) => {
    event.preventDefault();
    const field = $("login-key");
    const key = field.value.trim();
    field.value = "";
    return io.login(key);
  });
  on("logout", "click", () => { io.beforeLogout?.(); return run(async () => {
    io.drafts?.autoSave(); await io.drafts?.flush();
    const { remotePending } = await access.logout(); io.disconnect();
    if (!remotePending) window.location.replace("/login");
    if (remotePending) show(new Error("本机已退出，草稿仍保留。服务器会话尚未撤销；联网后将先撤销该会话，再重新登录。"));
  }); });
  on("reconnect", "click", () => {
    if (io.accessing || io.busy) return;
    if (!confirm("将保留旧上下文和未确认操作供核对，再建立独立的新同步上下文。旧操作不会在新身份下重发。继续重新接入？")) return;
    return run(async () => { io.disconnect(); await activate(await access.reconnect()); }, { connecting: true });
  });
  on("retained-export", "click", () => access.exportRetained());
  io.reconnectOnline = () => run(async () => activate(await access.restore({ allowOffline: false })));
  window.addEventListener("online", () => { if (io.session?.offline) io.reconnectOnline(); });
  window.addEventListener("pagehide", () => io.disconnect());
  // Let the page finish binding its features, then restore before the next paint.
  queueMicrotask(() => {
    restoring = false;
    return run(async () => activate(await access.restore()), {
      connecting: true, silentUnauthorized: true,
    }).finally(() => document.documentElement.classList.remove("workspace-starting"));
  });
}
