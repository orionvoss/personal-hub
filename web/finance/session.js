// The editor and finance read views share this page's write lock.
import { $ } from "/assets/shared/dom.js";
import { activateSync, rebuildBaseline } from "/assets/shared/sync.js";
import { bindAccessControls, createAccess } from "/assets/shared/access.js";
import { createPendingWrites, createSyncApi } from "/assets/shared/requests.js";
import { mountConflicts } from "/assets/shared/conflicts.js";
import { failure, status, show, safe, on } from "./ui.js";

export function createFinanceSession({ reset, lockFeatures, refresh, getEditor }) {
  const access = createAccess("finance");
  const io = { session: null, pending: null, busy: false, accessing: false, epoch: 0, reference: null, refresh };

  function lock() {
    const busy = io.busy || io.accessing;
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
  }

  function disconnect() {
    io.epoch++;
    io.session?.controller.abort();
    io.session = null;
    io.pending = null;
    io.busy = false;
    io.reference = null;
    $("login-form").hidden = false;
    for (const id of ["login-username", "login-password"]) $(id).parentElement.hidden = false;
    $("connect").hidden = false;
    $("logout").hidden = true;
    reset();
    conflicts.reset();
    lock();
    status("已退出登录。未确认操作仍保留，重新登录后可核对和原样重试。");
  }

  async function activate(saved) {
    const own = await activateSync(io, access, saved, safe, failure);
    if (saved.pending) io.pending = { ...saved.pending, own, durable: true };
    for (const id of ["login-username", "login-password"]) $(id).parentElement.hidden = true;
    $("connect").hidden = true;
    $("logout").hidden = false;
    lock();
    if (!io.pending) await refresh();
    else status("上次保存结果尚未确认，请先原样重试。", true);
  }

  async function baseline() {
    const own = io.session;
    if (!own?.baseline || io.pending || io.busy || io.accessing) return;
    io.busy = true;
    lock();
    try {
      await rebuildBaseline(io, access, own, safe, failure);
      status("全部类型基线已应用并确认。");
    } finally {
      if (own === io.session) {
        io.busy = false;
        lock();
      }
    }
  }

  function submit(operation) {
    const editing = getEditor().current;
    if (!editing) return;
    const original = editing.mode === "bill-period" ? editing.period : editing.snapshot;
    return io.commit("/finance/commands", "POST", {
      request_id: crypto.randomUUID(),
      id: original?.id || crypto.randomUUID(),
      base_version: original?.version || 0,
      operation,
    });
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
    api: createSyncApi(io, access, failure, endSession),
    lock,
    disconnect,
    submit,
    readView,
    ...createPendingWrites(io, access, {
      failure,
      canCommit: () => true,
      async confirmed(result, item) {
        getEditor().close();
        if (item.success) {
          const text = await item.success(result);
          if (io.session === item.own) status(typeof text === "string" ? text : "保存已确认。");
        } else {
          await refresh();
          if (io.session === item.own) status("保存已确认。");
        }
      },
      rejected: () => {},
      show,
      disconnect: endSession,
    }),
  });
  const conflicts = mountConflicts(io);
  bindAccessControls(io, access, activate, on, show);
  on("baseline", "click", baseline);
  on("retry", "click", io.sendPending);
  on("refresh", "click", refresh);
  return io;
}
