// The editor and finance read views share this page's write lock.
import { $ } from "/assets/shared/dom.js";
import { activateSync, rebuildBaseline } from "/assets/shared/sync.js";
import { bindAccessControls, createAccess } from "/assets/shared/access.js";
import { createPendingWrites, createSyncApi } from "/assets/shared/requests.js";
import { mountConflicts } from "/assets/shared/conflicts.js";
import { syncSchema, conflictConfig } from "/assets/domains.js";
import { financeOffline, validFinanceReceipt } from "./snapshot.js";
import { failure, status, show, safe, on } from "./ui.js";

export function createFinanceSession({ reset, lockFeatures, refresh, getEditor, rememberTransaction }) {
  const access = createAccess("finance");
  const io = { access, session: null, pending: null, busy: false, accessing: false, epoch: 0, reference: null, refresh };

  function lock() {
    const busy = io.busy || io.accessing || io.preparing || io.session?.syncing;
    document.querySelectorAll("[data-write]").forEach((n) => {
      n.disabled = !io.session || io.session.baseline || busy || !!io.pending;
    });
    for (const id of ["logout", "reconnect"]) $(id).disabled = busy;
    for (const id of ["refresh", "connect"]) {
      $(id).disabled = busy || !!io.pending || (!io.session && id !== "connect");
    }
    $("pending").hidden = !io.pending;
    $("retry").disabled = busy || !io.session;
    $("baseline").hidden = !io.session?.baseline;
    $("baseline").disabled = busy || !!io.pending;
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
    io.reference = null;
    $("login-form").hidden = false;
    $("logout").hidden = true;
    reset();
    conflicts.reset();
    lock();
    status("已退出登录。未确认操作仍保留，重新登录后可核对和原样重试。");
  }

  async function activate(saved) {
    const own = await activateSync(io, access, saved, safe, failure, syncSchema);
    if (saved.pending) io.pending = { ...saved.pending, own, durable: true };
    $("login-form").hidden = true;
    $("logout").hidden = false;
    lock();
    if (!io.pending) await refresh({ sync: false });
    else status("上次保存结果尚未确认，请先原样重试。", true);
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
    if (!editing || io.busy || io.pending || io.preparing || io.session?.syncing) return;
    if (io.session?.offline) throw new Error("离线时请保存草稿；删除、结束与跳过须联网后明确操作。");
    if (editing.needsReview) throw new Error("请先核对当前版本，再提交原基准草稿。");
    io.preparing = true;
    io.lock();
    let draft;
    try { draft = await io.drafts.saveCurrent("finance-editor"); }
    finally { io.preparing = false; io.lock(); }
    if (getEditor().current !== editing) return;
    const original = editing.mode === "bill-period" ? editing.period : editing.snapshot;
    return io.commit("/finance/commands", "POST", {
      request_id: crypto.randomUUID(),
      id: original?.id || editing.entityId,
      base_version: original?.version || 0,
      operation,
    }, undefined, draft ? {draftId: draft.id, draftRevision: draft.revision} : undefined);
  }

  async function readView(action) {
    if (!io.session || io.busy || io.accessing || io.pending) return;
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

  Object.assign(io, {
    api: createSyncApi(io, access, failure, endSession, { offline: financeOffline }),
    lock,
    disconnect,
    submit,
    readView,
    cacheLabel: (what) => io.session?.offline
      ? what + " · 离线缓存截至 " + (io.session.cacheAsOf ? new Date(io.session.cacheAsOf).toLocaleString() : "未知时间") + "；未缓存的范围不可用"
      : what + " · 本次服务器读取 " + new Date().toLocaleString(),
    ...createPendingWrites(io, access, {
      failure,
      validReceipt: validFinanceReceipt,
      canCommit: () => !io.session?.syncing,
      async confirmed(result, item, refreshViews) {
        if (item.path === "/finance/commands" && item.body.operation.type === "put" &&
            result.finance?.data.type === "transaction" && !result.finance.deleted)
          rememberTransaction?.(result.finance.data);
        getEditor().close();
        if (item.success) {
          const text = await item.success(result, refreshViews);
          if (io.session === item.own) status(typeof text === "string" ? text : "已保存到服务器，结果已确认。");
        } else {
          await refreshViews();
          if (io.session === item.own) status("已保存到服务器，结果已确认。");
        }
      },
      rejected: () => {},
      show,
      disconnect: endSession,
    }),
  });
  const conflicts = mountConflicts(io, conflictConfig);
  bindAccessControls(io, access, activate, on, show);
  on("baseline", "click", baseline);
  on("retry", "click", io.sendPending);
  on("refresh", "click", refresh);
  window.addEventListener("personal-hub-offline-change", lock);
  return io;
}
