// Account login is shared by Cookie. Each page keeps its own durable sync context.
export function createAccess(area) {
  let csrf = null, state = null, release = null, held = false;
  const ready = new Promise((resolve, reject) => {
    if (!navigator.locks) return reject(new Error("浏览器需要支持 Web Locks，才能安全保存待确认操作。"));
    navigator.locks.request("personal-hub-" + area, { ifAvailable: true }, async (lock) => {
      if (!lock) return reject(new Error("此页面已在其他标签使用。请回到该标签，或先关闭它。"));
      held = true;
      resolve();
      await new Promise((done) => { release = done; });
      held = false;
    }).catch(reject);
  });
  ready.catch(() => {});
  window.addEventListener("pagehide", () => release?.(), { once: true });
  window.addEventListener("pageshow", (event) => { if (event.persisted) window.location.reload(); });
  const db = new Promise((resolve, reject) => {
    const request = indexedDB.open("personal-hub-client", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("contexts");
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(new Error("无法打开本地同步状态；请勿清空待确认操作后重试。"));
  });
  async function transaction(write, value) {
    const database = await db;
    return new Promise((resolve, reject) => {
      const tx = database.transaction("contexts", write ? "readwrite" : "readonly", { durability: "strict" });
      const request = write ? tx.objectStore("contexts").put(value, area) : tx.objectStore("contexts").get(area);
      tx.oncomplete = () => resolve(write ? value : request.result);
      tx.onerror = tx.onabort = () => reject(new Error("无法保存本地同步状态。操作未发送；请保留此页面。"));
    });
  }
  async function load() {
    await ready;
    if (!held) throw new Error("页面同步上下文已关闭，请刷新。");
    if (!state) state = await transaction(false) || { format: 1, client: null, generation: null, cursor: 0, snapshots: [], pending: null };
    if (state.format !== 1 || !Number.isSafeInteger(state.cursor) || state.cursor < 0 || !Array.isArray(state.snapshots))
      throw new Error("本地同步状态损坏。请恢复原状态或核对未确认操作，不能猜测继续。");
    return state;
  }
  async function raw(path, method = "GET", body) {
    const headers = {};
    if (csrf) headers["X-Personal-Hub-CSRF"] = csrf;
    if (path === "/auth/login") headers["X-Personal-Hub-Login"] = "1";
    if (body !== undefined) headers["Content-Type"] = "application/json";
    const response = await fetch(path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body), credentials: "same-origin", mode: "same-origin", redirect: "error", cache: "no-store" });
    const data = await response.json();
    if (!response.ok) throw Object.assign(new Error(response.status === 401 ? "请使用账号密码登录。" : response.status === 429 ? "登录尝试过多，请稍后再试。" : "无法接入：" + data.error), { status: response.status, code: data.error });
    return data;
  }
  async function restore() {
    await load();
    const session = await raw("/auth/session");
    csrf = session.csrf;
    const context = await raw("/auth/client", "POST", state.client);
    if (state.client && state.client.id !== context.client.id) throw new Error("同步身份发生变化，已停止接入。");
    state.client = context.client;
    await transaction(true, state);
    return state;
  }
  async function login(username, password) {
    await load();
    await raw("/auth/login", "POST", { username, password });
    return restore();
  }
  async function save(values) {
    await load();
    state = { ...state, ...structuredClone(values) };
    await transaction(true, state);
  }
  function headers() {
    if (!csrf || !state?.client) throw new Error("请先登录。");
    return { "X-Personal-Hub-CSRF": csrf, "X-Personal-Hub-Client": state.client.id, "X-Personal-Hub-Client-Proof": state.client.secret };
  }
  async function logout() { await raw("/auth/logout", "POST", {}); csrf = null; }
  async function reconnect() {
    const session=await raw("/auth/session");
    csrf=session.csrf;
    await load();
    const database=await db;
    await new Promise((resolve,reject)=>{
      const tx=database.transaction("contexts","readwrite",{durability:"strict"});
      tx.objectStore("contexts").put(state,area+":retained:"+(state.client?.id||crypto.randomUUID()));
      const fresh={format:1,client:null,generation:null,cursor:0,snapshots:[],pending:null};
      tx.objectStore("contexts").put(fresh,area);
      tx.oncomplete=()=>{state=fresh;resolve();};tx.onabort=tx.onerror=()=>reject(new Error("无法保留旧上下文，已停止重新接入。"));
    });
    return restore();
  }
  async function exportRetained() {
    await raw("/auth/session");
    const database=await db;
    const retained=await new Promise((resolve,reject)=>{
      const tx=database.transaction("contexts","readonly"), store=tx.objectStore("contexts"), keys=store.getAllKeys(), values=store.getAll();
      tx.oncomplete=()=>resolve(values.result.filter((_,index)=>String(keys.result[index]).startsWith(area+":retained:")));
      tx.onerror=()=>reject(new Error("无法读取保留的上下文。"));
    });
    const link=document.createElement("a"), url=URL.createObjectURL(new Blob([JSON.stringify({format:1,area,retained},null,2)],{type:"application/json"}));
    link.href=url;link.download="personal-hub-"+area+"-retained.json";link.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
  }
  return { restore, login, save, load, headers, logout, reconnect, exportRetained };
}
