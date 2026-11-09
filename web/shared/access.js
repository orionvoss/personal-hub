// Cookie access is shared across pages. Each page holds one durable sync context.
import { $ } from "/assets/shared/dom.js";
import { requestJSON } from "/assets/shared/requests.js";

function freshState() {
  return { format: 1, client: null, generation: null, cursor: 0, snapshots: [], pending: null };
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

export function createAccess(area) {
  let csrf = null, state = null, release = null, held = false;
  const ready = new Promise((resolve, reject) => {
    if (!navigator.locks) return reject(new Error("浏览器需要支持 Web Locks，才能安全保存待确认操作。"));
    navigator.locks.request("personal-hub-" + area, { ifAvailable: true }, async (lock) => {
      if (!lock) return reject(new Error("此页面已在其他标签使用。请回到该标签，或先关闭它。"));
      held = true;
      resolve();
      await new Promise((done) => { release = done; });
    }).catch(reject);
  });
  ready.catch(() => {});
  window.addEventListener("pagehide", () => { held = false; release?.(); }, { once: true });
  window.addEventListener("pageshow", (event) => { if (event.persisted) window.location.reload(); });

  const db = new Promise((resolve, reject) => {
    const request = indexedDB.open("personal-hub-client", 1);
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
      tx.oncomplete = () => resolve(result?.());
      tx.onabort = () => reject(new Error("无法完成本地同步状态操作。请保留此页面并重试。"));
    });
  }

  async function load() {
    await ready;
    if (!held) throw new Error("页面同步上下文已关闭，请刷新。");
    if (!state) {
      const saved = await transaction("readonly", (store) => {
        const request = store.get(area);
        return () => request.result;
      });
      state = saved ?? freshState();
    }
    const pending = state.pending;
    if (state.format !== 1 || !Number.isSafeInteger(state.cursor) || state.cursor < 0
        || !Array.isArray(state.snapshots) || (state.client !== null && !validClient(state.client))
        || (state.baselinePending !== undefined && typeof state.baselinePending !== "boolean")
        || (state.cursor > 0 && !state.snapshots.length)
        || (pending !== null && (!state.client || typeof pending?.path !== "string"
          || !pending.path.startsWith("/") || !["POST", "PUT", "DELETE"].includes(pending.method)
          || typeof pending.generation !== "string" || !pending.body || typeof pending.body !== "object"))) {
      throw new Error("本地同步状态损坏。请恢复原状态或核对未确认操作，不能猜测继续。");
    }
    return state;
  }

  async function writeState(next) {
    await transaction("readwrite", (store) => { store.put(next, area); });
    state = next;
  }

  function raw(path, method = "GET", body) {
    const headers = {};
    if (csrf) headers["X-Personal-Hub-CSRF"] = csrf;
    if (path === "/auth/login") headers["X-Personal-Hub-Login"] = "1";
    if (body !== undefined) headers["Content-Type"] = "application/json";
    return requestJSON(path, { method, headers, body }, (code, status) =>
      authFailure(path === "/auth/login" && status === 401 ? "invalid_access_key" : code, status));
  }

  async function sessionProof() {
    const session = await raw("/auth/session");
    if (typeof session.csrf !== "string") throw authFailure("invalid_session_response");
    csrf = session.csrf;
  }

  async function restore() {
    const saved = await load();
    await sessionProof();
    const { client } = await raw("/auth/client", "POST", saved.client);
    if (!validClient(client) || (saved.client && (saved.client.id !== client.id || saved.client.secret !== client.secret))) {
      throw new Error("同步身份发生变化，已停止接入。");
    }
    await writeState({ ...saved, client });
    return state;
  }

  async function login(key) {
    await load();
    await raw("/auth/login", "POST", { access_key: key });
    return restore();
  }

  async function save(values, clientId) {
    const saved = await load();
    if (saved.client?.id !== clientId) throw authFailure("cancelled");
    await writeState({ ...saved, ...values });
  }

  function headers(clientId) {
    if (!csrf || !state?.client || state.client.id !== clientId) throw authFailure("cancelled");
    return {
      "X-Personal-Hub-CSRF": csrf,
      "X-Personal-Hub-Client": state.client.id,
      "X-Personal-Hub-Client-Proof": state.client.secret,
    };
  }

  async function logout() {
    try {
      await raw("/auth/logout", "POST", {});
    } catch (error) {
      if (error.status !== 401) throw error;
    }
    csrf = null;
  }

  async function reconnect() {
    await sessionProof();
    const saved = await load();
    const fresh = freshState();
    await transaction("readwrite", (store) => {
      store.put(saved, area + ":retained:" + (saved.client?.id || crypto.randomUUID()));
      store.put(fresh, area);
    });
    state = fresh;
    return restore();
  }

  async function exportRetained() {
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

  return { restore, login, save, load, headers, logout, reconnect, exportRetained };
}

export function bindAccessControls(io, access, activate, on, show) {
  async function run(action, { connecting = false, silentUnauthorized = false } = {}) {
    if (io.accessing || io.busy) return;
    io.accessing = true;
    io.lock();
    try {
      await action();
    } catch (error) {
      if (connecting && !(silentUnauthorized && error.status === 401)) io.disconnect();
      if (!silentUnauthorized || error.status !== 401) show(error);
    } finally {
      io.accessing = false;
      io.lock();
    }
  }

  on("login-form", "submit", (event) => {
    event.preventDefault();
    return run(async () => {
      const field = $("login-key");
      const key = field.value.trim();
      field.value = "";
      await activate(await access.login(key));
    }, { connecting: true });
  });
  on("logout", "click", () => run(async () => { await access.logout(); io.disconnect(); }));
  on("reconnect", "click", () => {
    if (io.accessing || io.busy) return;
    if (!confirm("将保留旧上下文和未确认操作供核对，再建立独立的新同步上下文。旧操作不会在新身份下重发。继续重新接入？")) return;
    return run(async () => { io.disconnect(); await activate(await access.reconnect()); }, { connecting: true });
  });
  on("retained-export", "click", () => access.exportRetained());
  window.addEventListener("pagehide", () => io.disconnect());
  setTimeout(() => run(async () => activate(await access.restore()), {
    connecting: true, silentUnauthorized: true,
  }), 0);
}
