import { localTimestamp } from "/assets/shared/preferences.js";
import { node } from "/assets/shared/dom.js";
import { revealPanel } from "/assets/shared/shell.js";
import { writeResultUnknown } from "/assets/shared/requests.js";

// Local form drafts are never a command queue. Only a domain's explicit submit sends a mutation.
export function createDraftManager({ io, area, show = () => {}, pendingNote = "" }) {
  const adapters = new Map(), baselines = new Map(), writes = new Set();
  let restoring = false, renderSerial = 0, currentKind = null;
  const panel = node("section", undefined, "offline-panel"); panel.id = "offline-drafts-" + area;
  panel.setAttribute("aria-label", "离线状态与本机草稿");
  const heading = node("h2", "本机草稿与离线副本"), mode = node("p", "登录后可保存本机草稿。", "offline-state");
  mode.setAttribute("role", "status");
  const note = node("p", "本机草稿不代表已保存到服务器。恢复后核对，再明确保存；不会自动入账或发送邮件。草稿与离线副本都在此浏览器中，清理站点数据会移除它们，更新网页外壳不会。", "offline-help");
  const copies = node("p", "", "offline-help"), requests = node("p", "", "offline-state");
  const controls = node("div", undefined, "offline-controls"), reconnect = node("button", "重新连接并核对会话");
  reconnect.type = "button";
  const save = node("button", "保存当前本机草稿"); save.type = "button";
  const message = node("p", "", "offline-message"); message.setAttribute("role", "status");
  const list = node("div", undefined, "offline-draft-list");
  controls.append(reconnect, save); panel.append(heading, mode, copies, requests, note, controls, message, list);
  const main = document.querySelector("main") || document.body;
  main.insertBefore(panel, main.querySelector(":scope > footer"));
  if (!document.querySelector('link[data-personal-hub-offline]')) {
    const link = document.createElement("link"); link.rel = "stylesheet";
    link.href = "/assets/shared/offline.css"; link.dataset.personalHubOffline = ""; document.head.append(link);
  }
  function report(text, error = false) {
    message.textContent = text; message.classList.toggle("error", error); show(text, error);
  }
  const ownBinding = (record, own = io.session) => own && record.clientId === own.clientId && record.generation === own.generation;
  const signature = (record) => JSON.stringify([record.entityId, record.createId, record.snapshot, record.form]);
  function capture(kind) {
    const adapter = adapters.get(kind); if (!adapter) return null;
    const raw = adapter.capture();
    if (!raw) return null;
    if (typeof raw.then === "function") throw new Error("领域草稿必须先完成输入捕获，再调用保存。");
    const copy = structuredClone(raw);
    if (typeof copy.id !== "string" || !copy.id || typeof copy.entityId !== "string" || !copy.entityId || !copy.form)
      throw new Error("草稿缺少稳定身份或表单内容，未保存。");
    return { ...copy, kind };
  }
  function begin(kind) {
    if (restoring) return;
    const record = capture(kind);
    if (record) { baselines.set(kind, { id: record.id, signature: signature(record) }); currentKind = kind; }
    else baselines.delete(kind);
  }
  async function persist(record, own) {
    if (!own || io.session !== own || !own.generation) throw new Error("请先接入已有同步身份，再保存本机草稿。");
    const bytes = new TextEncoder().encode(JSON.stringify(record)).length;
    if (bytes > 2 * 1024 * 1024) throw new Error("单份草稿超过 2 MiB，未覆盖原草稿。");
    let stored;
    await io.access.updateState((saved) => {
      if (saved.generation !== own.generation) throw new Error("同步世代已改变，旧草稿不能转移到新上下文。");
      const existing = saved.drafts.find((draft) => draft.id === record.id);
      if (existing && !ownBinding(existing, own)) throw new Error("草稿属于另一个同步上下文，未覆盖。");
      stored = { ...record, draftFormat: 1, clientId: own.clientId, generation: own.generation,
        revision: (existing?.revision || 0) + 1, savedAt: new Date().toISOString(), bytes };
      const drafts = saved.drafts.filter((draft) => draft.id !== record.id).concat(stored);
      if (drafts.length > 256 || drafts.reduce((sum, draft) => sum + (draft.bytes || 0), 0) > 32 * 1024 * 1024)
        throw new Error("本机草稿已达 256 份或 32 MiB，请先核对并移除不需要的草稿。");
      return { ...saved, drafts };
    }, own.clientId);
    await render(); return stored;
  }
  function enqueue(record) {
    const next = { id: record.id, signature: signature(record) }, previous = baselines.get(record.kind);
    // When a new activity becomes a task (or vice versa), a single draft ID
    // follows that choice. Returning to the prior editor must capture it again.
    for (const [kind, baseline] of baselines)
      if (kind !== record.kind && baseline.id === record.id) baselines.delete(kind);
    baselines.set(record.kind, next);
    const task = persist(record, io.session);
    writes.add(task);
    task.then(() => { writes.delete(task); }, () => {
      writes.delete(task);
      if (baselines.get(record.kind) === next) {
        if (previous) baselines.set(record.kind, previous); else baselines.delete(record.kind);
      }
    });
    return task;
  }
  function register(kind, adapter) {
    if (!kind || typeof adapter?.capture !== "function" || typeof adapter.restore !== "function")
      throw new Error("无效的领域草稿接口。");
    adapters.set(kind, adapter); render(); return () => adapters.delete(kind);
  }
  async function saveCurrent(kind, { announce = true } = {}) {
    if (restoring) return null;
    if (io.pending) throw new Error("请先核对结果未知的原请求，再保存其他编辑。");
    let record = (kind || currentKind) ? capture(kind || currentKind) : null;
    if (!record && !kind) for (const candidate of adapters.keys()) { record = capture(candidate); if (record) break; }
    if (!record) return null;
    currentKind = record.kind;
    if (!announce) {
      io.writeProgress = "正在保存";
      io.lock();
    }
    let stored;
    try { stored = await enqueue(record); }
    finally {
      if (!announce) { io.writeProgress = ""; io.lock(); }
    }
    if (announce) report("已保存到本机；尚未提交服务器。联网后打开草稿核对，再明确保存。");
    return stored;
  }
  function autoSave(kind) {
    if (restoring || !io.session || io.pending) return;
    if (!kind) { for (const candidate of adapters.keys()) autoSave(candidate); return; }
    try {
      const record = capture(kind); if (!record) return;
      currentKind = kind;
      const baseline = baselines.get(kind);
      if (baseline?.id === record.id && baseline.signature === signature(record)) return;
      // Capture and enqueue before returning from the input event, including a change back to the original value.
      enqueue(record).catch((error) => report(error.message, true));
    } catch (error) { report(error.message, true); }
  }
  async function flush() {
    await Promise.all([...writes]);
  }
  async function records() {
    if (!io.session) return [];
    const saved = await io.access.load();
    return saved.drafts.filter((record) => ownBinding(record)).sort((a, b) => b.savedAt.localeCompare(a.savedAt));
  }
  async function remove(id) {
    const own = io.session; if (!own) return;
    await io.access.updateState((saved) => {
      if (saved.pending?.draftId === id) throw new Error("此草稿关联结果未知的请求，请先核对原请求。");
      return { ...saved, drafts: saved.drafts.filter((record) => record.id !== id || !ownBinding(record, own)) };
    }, own.clientId);
    await render();
  }
  async function restore(id) {
    if (restoring || io.pending || io.busy || io.accessing || io.preparing || io.loading) throw new Error("请先完成或核对当前请求，再恢复草稿。");
    for (const kind of adapters.keys()) autoSave(kind);
    await flush();
    const record = (await records()).find((item) => item.id === id);
    if (!record) throw new Error("草稿不在当前同步身份与世代中。");
    const adapter = adapters.get(record.kind);
    if (!adapter || record.draftFormat !== 1) throw new Error("当前页面无法打开这份草稿，请保留原数据并使用匹配版本。");
    restoring = true;
    try { await adapter.restore(structuredClone(record)); }
    finally { restoring = false; }
    begin(record.kind); currentKind = record.kind;
    report("已恢复草稿和原共同版本。联网后核对当前状态；提交仍使用原版本，冲突须手动处理。");
  }
  async function render() {
    const ticket = ++renderSerial, own = io.session;
    const offline = own?.offline;
    mode.textContent = !own ? "尚未接入。本机草稿保留，接入原身份后可核对。" : offline
      ? "正在查看离线副本 · 当前登录尚未验证"
      : "已连接 · 保存到服务器须以确认回执为准";
    const unknown = writeResultUnknown(io);
    requests.textContent = !own ? "" : unknown
      ? "尚待核对：有 1 个提交未取得确认回执，可能已经保存到服务器。请使用原请求核对入口，不要重复新建。" + pendingNote
      : io.pending?.phase === "sending" ? "正在保存" : "没有尚待核对的提交请求；本机草稿仍须单独打开并保存。";
    requests.classList.toggle("error", unknown);
    if (io.pending) message.textContent = "";
    reconnect.disabled = !own || io.busy || io.accessing;
    save.disabled = !own || !!io.pending || io.busy || io.accessing || restoring;
    if (!own) { list.replaceChildren(); message.textContent = ""; copies.textContent = ""; return; }
    try {
      const saved = await io.access.load(); if (ticket !== renderSerial || own !== io.session) return;
      const drafts = saved.drafts.filter((record) => ownBinding(record, own)).sort((a, b) => b.savedAt.localeCompare(a.savedAt));
      if (!drafts.length && !message.classList.contains("error")) message.textContent = "";
      copies.textContent = own.syncIncomplete
        ? "服务器快照的本机副本尚不完整，当前列表不能当作全部数据。请联网完成读取。"
        : saved.syncedAt
          ? "服务器已确认数据的本机副本保存于 " + localTimestamp(saved.syncedAt) + "。这是快照保存时间，不是最近联网时间，也不表示本机草稿已提交。"
          : "尚无完整服务器快照的保存时间；只可查看已经缓存的查询。";
      if (offline) copies.textContent += " 各查询可能保存于不同时间，具体以当前列表的读取依据为准；未缓存的范围需要联网读取。";
      list.replaceChildren();
      for (const record of drafts) {
        const row = node("div", undefined, "offline-draft-row"), adapter = adapters.get(record.kind);
        const label = typeof adapter?.label === "function" ? adapter.label(record) : adapter?.label || record.kind;
        const basis = io.pending?.draftId === record.id ? (unknown ? " · 关联提交尚待核对" : "")
          : record.snapshot?.version ? " · 基于服务器版本 " + record.snapshot.version
            : " · 新建草稿，尚未保存到服务器";
        row.append(node("strong", label), node("small", "已保存到本机 · " + localTimestamp(record.savedAt) + basis));
        const actions = node("div", undefined, "offline-controls"), open = node("button", "恢复此草稿"), drop = node("button", "删除本机草稿");
        open.type = drop.type = "button"; open.disabled = !adapter || !!io.pending; drop.disabled = io.pending?.draftId === record.id;
        open.onclick = () => restore(record.id).catch((error) => report(error.message, true));
        let armed = false;
        drop.onclick = () => {
          if (!armed) { armed = true; drop.textContent = "确认删除此本机草稿"; return; }
          remove(record.id).catch((error) => report(error.message, true));
        };
        actions.append(open, drop); row.append(actions); list.append(row);
      }
      if (!drafts.length) list.append(node("p", "暂无当前上下文的本机草稿。", "offline-help"));
    } catch (error) { if (ticket === renderSerial) message.textContent = error.message; }
  }
  function showPanel() { render(); revealPanel(panel); panel.scrollIntoView({ block: "start" }); }
  const manager = { register, begin, saveCurrent, autoSave, flush, showPanel, refresh: render, list: records, restore, remove, discard: remove,
    get restoring() { return restoring; } };
  io.drafts = manager;
  io.saveOfflineDraft = async (kind, close) => {
    if (!io.session?.offline) return false;
    const own = io.session, previousPreparing = io.preparing;
    io.preparing = true; io.lock();
    try {
      const record = await saveCurrent(kind);
      if (!record) throw new Error("当前没有可保存的领域表单。");
      if (own === io.session && capture(kind)?.id === record.id) await close?.();
      report("已保存本机草稿。未提交服务器，也未产生交易；联网后从草稿列表打开核对。每份草稿都须明确提交。");
    } finally { if (own === io.session) { io.preparing = previousPreparing; io.lock(); } }
    return true;
  };
  reconnect.onclick = () => io.reconnectOnline?.();
  save.onclick = () => saveCurrent().then((record) => { if (!record) report("请先打开要编辑的内容。"); }).catch((error) => report(error.message, true));
  window.addEventListener("personal-hub-offline-change", render);
  window.addEventListener("personal-hub-drafts-change", render);
  document.addEventListener("visibilitychange", () => { if (document.visibilityState === "hidden") flush().catch(() => {}); });
  render(); return manager;
}
