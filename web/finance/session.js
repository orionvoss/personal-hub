import { localTimestamp } from "/assets/shared/preferences.js";
// The editor and finance read views share this page's write lock.
import { $ } from "/assets/shared/dom.js";
import { activateSync, rebuildBaseline } from "/assets/shared/sync.js";
import { bindAccessControls, createAccess } from "/assets/shared/access.js";
import { createPendingWrites, createSyncApi } from "/assets/shared/requests.js";
import { mountConflicts } from "/assets/shared/conflicts.js";
import { syncSchema, conflictConfig } from "/assets/domains.js";
import { financeOffline, validFinanceReceipt } from "./snapshot.js";
import { failure, readMessage, status, show, safe, on } from "./ui.js";

export function createFinanceSession({ reset, lockFeatures, refresh, getEditor, onReceipt, changesApplied }) {
  const access = createAccess("finance");
  const io = { access, session: null, pending: null, busy: false, accessing: false, epoch: 0, reference: null, refresh,
    saveProgress: "", completion: null };

  function lock() {
    const busy = io.busy || io.accessing || io.preparing || io.session?.syncing;
    document.querySelectorAll("[data-write]").forEach((n) => {
      n.disabled = !io.session || io.session.baseline || busy || !!io.pending || !!io.completion;
    });
    for (const id of ["logout", "reconnect"]) $(id).disabled = busy;
    for (const id of ["refresh", "connect"]) {
      $(id).disabled = busy || io.writeResultUnknown() || (!io.session && id !== "connect");
    }
    $("pending").hidden = !io.writeResultUnknown();
    $("retry").disabled = busy || !io.session;
    $("baseline").hidden = !io.session?.baseline;
    $("baseline").disabled = busy || !!io.pending || !!io.completion;
    lockFeatures();
    io.drafts?.refresh();
  }

  function disconnect() {
    io.epoch++;
    io.session?.controller.abort();
    io.session = null;
    io.pending = null;
    io.busy = false;
    io.preparing = false;
    io.saveProgress = "";
    io.completion = null;
    io.reference = null;
    $("login-form").hidden = false;
    $("logout").hidden = true;
    reset();
    conflicts.reset();
    lock();
    status("已退出登录。未确认操作仍保留，重新登录后可核对和原样重试。");
  }

  async function activate(saved) {
    const previous = io.session;
    const own = await activateSync(io, access, saved, safe, failure, syncSchema);
    const sameContext = previous?.clientId === own.clientId && previous?.generation === own.generation;
    const receipt = sameContext ? io.pending?.result : null;
    io.pending = saved.pending ? { ...saved.pending, own, durable: true, result: receipt } : null;
    if (!sameContext) io.completion = null;
    $("login-form").hidden = true;
    $("logout").hidden = false;
    lock();
    if (!io.pending && !io.completion) {
      // Authentication and sync have succeeded. A failed view can be retried in this session.
      try { await refresh({ sync: false, invalidate: true }); }
      catch (error) {
        if (own !== io.session) throw error;
        show(error);
      }
    } else if (io.writeResultUnknown()) status("上次保存结果尚未确认，请先原样重试。", true);
  }

  async function baseline() {
    const own = io.session;
    if (!own?.baseline || io.pending || io.busy || io.accessing) return;
    io.busy = true;
    lock();
    try {
      await rebuildBaseline(io, access, own, safe, failure, syncSchema);
      status("全部类型基线已应用并确认。");
    } finally {
      if (own === io.session) {
        io.busy = false;
        lock();
      }
    }
  }

  async function submit(operation) {
    const editing = getEditor().current;
    const own = io.session;
    if (!own || !editing || io.busy || io.pending || io.completion || io.preparing || io.accessing || own.syncing) return;
    if (own.offline) throw new Error("离线时请保存草稿；删除、结束与跳过须联网后明确操作。");
    if (editing.needsReview) throw new Error("请先核对当前版本，再提交原基准草稿。");
    io.preparing = true;
    io.saveProgress = "正在保存";
    $("form-error").textContent = "";
    status("正在保存");
    io.lock();
    let draft;
    try { draft = await io.drafts.saveCurrent("finance-editor", { announce: false }); }
    finally {
      if (own === io.session) { io.preparing = false; io.saveProgress = ""; io.lock(); }
    }
    if (own !== io.session || getEditor().current !== editing) return;
    const original = editing.mode === "bill-period" ? editing.period : editing.snapshot;
    return io.commit("/finance/commands", "POST", {
      request_id: crypto.randomUUID(),
      id: original?.id || editing.entityId,
      base_version: original?.version || 0,
      operation,
    }, undefined, draft ? {draftId: draft.id, draftRevision: draft.revision} : undefined);
  }

  async function readView(action) {
    if (!io.session || io.busy || io.accessing || io.pending || io.completion) return;
    const own = io.session;
    io.busy = true;
    lock();
    try {
      await action();
    } finally {
      if (own === io.session) {
        io.busy = false;
        lock();
      }
    }
  }

  function endSession(error) {
    disconnect();
    status(error.message, true);
  }

  async function completeWrite() {
    const own = io.session, completion = io.completion;
    try {
      if (completion.stage === "sync") {
        io.lock();
        if (own.offline) throw new Error("当前离线，请恢复网络后重试。");
        await io.sync();
        if (own !== io.session) return;
        if (own.offline || own.syncIncomplete || own.baseline || (completion.result.sequence ?? 0) > own.cursor)
          throw new Error("服务器同步尚未覆盖本次保存。");
        completion.stage = "views";
      }
      io.lock();
      await refresh({ sync: false, confirmedWrite: true });
      if (own !== io.session) return;
      const { result, item } = completion;
      const message = await item.success?.(result, () => refresh({ sync: false, confirmedWrite: true }));
      if (own !== io.session) return;
      io.completion = null;
      if (item.path === "/finance/commands") getEditor().close();
      status(typeof message === "string" ? message : "已保存到服务器，结果已确认。");
    } catch (error) {
      if (own !== io.session) return;
      const text = "已保存到服务器。" + (completion.stage === "sync" ? "同步失败：" : "视图刷新失败：") + readMessage(error);
      status(text);
      $("form-error").textContent = text;
    }
  }

  async function retryCompletion() {
    if (!io.session || io.busy || io.accessing) return;
    if (!io.completion && !io.pending?.result) return refresh();
    if (io.session.offline) await io.reconnectOnline();
    if (!io.session || io.session.offline || io.busy || io.accessing) return;
    $("form-error").textContent = "";
    status("已保存到服务器，正在更新页面。");
    if (io.pending?.result) return io.sendPending();
    if (!io.completion) return;
    const own = io.session;
    io.busy = true;
    io.lock();
    try { await completeWrite(); }
    finally { if (own === io.session) { io.busy = false; io.lock(); } }
  }

  Object.assign(io, {
    api: createSyncApi(io, access, failure, endSession, { offline: financeOffline }),
    changesApplied,
    lock,
    disconnect,
    submit,
    readView,
    retryCompletion,
    cacheLabel: (what) => io.session?.offline
      ? what + " · 离线缓存截至 " + (io.session.cacheAsOf ? localTimestamp(io.session.cacheAsOf) : "未知时间") + "；未缓存的范围不可用"
      : what + " · 本次服务器读取 " + localTimestamp(Date.now()),
    ...createPendingWrites(io, access, {
      failure,
      validReceipt: validFinanceReceipt,
      canCommit: () => !io.session?.syncing && !io.completion,
      async settle(result, item) {
        io.completion = { result, item, stage: "sync" };
        onReceipt(result, item);
        await completeWrite();
      },
      rejected: () => {},
      show(error, item) {
        if (!$("editor").open) return show(error);
        const text = item?.result ? "已保存到服务器。本机回执记录更新失败：" + error.message : error.message;
        $("form-error").textContent = text;
        status(text);
      },
      disconnect: endSession,
    }),
  });
  const conflicts = mountConflicts(io, conflictConfig);
  bindAccessControls(io, access, activate, on, show);
  on("baseline", "click", baseline);
  on("retry", "click", io.sendPending);
  on("refresh", "click", retryCompletion);
  window.addEventListener("personal-hub-offline-change", lock);
  return io;
}
