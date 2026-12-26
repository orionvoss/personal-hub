// The independent entry page shares only the access gate with the workbench.
import { deriveLoginKey } from "/assets/shared/hub-key.js";
import { saveDisplayZone } from "/assets/shared/preferences.js";
import { requestJSON } from "/assets/shared/requests.js";

const gateKey = "shared:access-gate";
const areaInvalid = (saved) => saved.localAccess === false
  && ["sync_generation_mismatch", "sync_protocol_upgrade_required"].includes(saved.invalidReason);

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

export function createAccess() {
  let csrf = null, release = null, held = false, closing = false, writing = 0;
  let updates = Promise.resolve();
  const channel = typeof BroadcastChannel === "function" ? new BroadcastChannel("personal-hub-access") : null;
  function notifyBlocked() { csrf = null; }
  if (channel) channel.onmessage = (event) => {
    if (event.data?.type !== "blocked") return;
    readGate().then((gate) => {
      if (gate.blocked) notifyBlocked();
    }).catch(notifyBlocked);
  };

  const ready = new Promise((resolve, reject) => {
    if (!navigator.locks) return reject(new Error("浏览器需要支持 Web Locks，才能安全保存待确认操作。"));
    navigator.locks.request("personal-hub-entry", { ifAvailable: true, mode: "shared" }, async (lock) => {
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

  async function transaction(mode, operate) {
    const database = await db;
    if (mode === "readwrite" && !held) throw authFailure("cancelled");
    return new Promise((resolve, reject) => {
      const tx = database.transaction("contexts", mode, { durability: "strict" });
      const result = operate(tx.objectStore("contexts"));
      tx.oncomplete = () => {
        try { resolve(result?.()); } catch (error) { reject(error); }
      };
      tx.onabort = () => {
        reject(new Error("无法完成本地同步状态操作。请保留此页面并重试。"));
      };
    });
  }

  // This separate record is shared by every module; snapshots remain in their own contexts.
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
  function enqueueWrite(action) {
    if (closing) return Promise.reject(authFailure("cancelled"));
    writing++;
    const task = updates.then(action);
    updates = task.catch(() => {}).finally(() => { writing--; });
    return task;
  }

  function raw(path, method = "GET", body) {
    const headers = {};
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

  async function login(key) {
    return ownerAccess(async () => {
      if ((await readGate()).logoutPending) await finishLogout();
      const before = await readGate();
      const authKey = await deriveLoginKey(key);
      key = "";
      try {
        const session = await raw("/auth/login", "POST", { auth_key: authKey });
        useSessionProof(session);
      }
      catch (error) { if (error.status === 401) await blockGate(false); throw error; }
      await updateGate((current) => {
        if (current.revision !== before.revision) throw authFailure("cancelled");
        return { ...current, blocked: false, logoutPending: false, revision: current.revision + 1 };
      });
      await globalThis.caches?.delete("personal-hub-signed-out").catch(() => {});
    });
  }

  async function finishLogout() {
    try { await sessionProof(); await raw("/auth/logout", "POST", {}); }
    catch (error) { if (error.status !== 401) throw error; }
    csrf = null;
    await updateGate((current) => ({ ...current, blocked: true, logoutPending: false, revision: current.revision + 1 }));
    channel?.postMessage({ type: "blocked" });
  }

  return { login };
}
