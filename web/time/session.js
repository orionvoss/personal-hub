// Day and calendar feature tickets stay on this page; one coordinator handles all writes.
import { $ } from "/assets/shared/dom.js";
import { activateSync, rebuildBaseline } from "/assets/shared/sync.js";
import { bindAccessControls, createAccess } from "/assets/shared/access.js";
import { createPendingWrites, createSyncApi } from "/assets/shared/requests.js";
import { mountConflicts } from "/assets/shared/conflicts.js";
import { createDraftManager } from "/assets/shared/drafts.js";
import { syncSchema, conflictConfig } from "/assets/domains.js";
import { timeOffline, validTimeReceipt } from "./snapshot.js";
import { ApiFailure, safeInteger, message, notice, showError, on } from "./ui.js";

export function createTimeSession({ reset, lockFeatures, refresh, conflict, openTodo }) {
  const access = createAccess("time");
  const failure = (code, status) => new ApiFailure(code, status);
  const io = {
    session: null,
    pending: null,
    busy: false,
    accessing: false,
    preparing: false,
    loading: false,
    serial: 0,
    loadSerial: 0,
    editSerial: 0,
    refresh,
  };

  function connectionLabel() {
    if (!io.session) return;
    $("connection-label").textContent = io.session.offline ? "离线本地副本（未验证登录）" : "已登录 Personal Hub";
    $("connection-help").textContent = io.session.offline
      ? "仅查看已缓存内容和保存本地草稿。联网后重新验证登录，再打开草稿核对提交。"
      : "日程使用独立同步进度。登录状态可跨页面保持。";
  }

  function lock() {
    const busy = io.busy || io.accessing || !!io.session?.syncing;
    document.querySelectorAll("[data-write]").forEach((n) => {
      n.disabled = !io.session || io.session.baseline || busy || io.preparing || io.loading || !!io.pending;
    });
    for (const id of ["connect", "logout", "reconnect"]) $(id).disabled = busy;
    $("retry-panel").hidden = !io.writeResultUnknown();
    $("retry").disabled = busy || !io.session;
    $("baseline").hidden = !io.session || !io.session.baseline;
    $("baseline").disabled = busy || io.preparing || io.loading || !!io.pending;
    lockFeatures();
    for (const [id, label] of [["save-project", "保存"], ["save-todo", "保存待办"], ["save-todo-repeat", "保存系列"]]) {
      $(id).formNoValidate = !!io.session?.offline;
      $(id).textContent = io.session?.offline ? "保存离线草稿" : label;
    }
    $("save-event").formNoValidate = !!io.session?.offline;
    if (io.session?.offline) {
      for (const id of ["delete-event", "delete-todo", "delete-project", "delete-todo-repeat", "end-todo-repeat",
        "skip-todo", "materialize-todo-occurrence", "complete-todo-occurrence", "skip-todo-occurrence"])
        $(id).disabled = true;
      $("series-exceptions").querySelectorAll("[data-write]").forEach((button) => { button.disabled = true; });
    }
    io.drafts?.refresh();
  }

  function disconnect(text = "已退出登录。未确认操作仍保存在此浏览器，重新登录后可核对和原样重试。") {
    io.drafts?.autoSave();
    io.serial++;
    io.loadSerial++;
    io.editSerial++;
    io.preparing = false;
    io.session?.controller.abort();
    io.session = null;
    io.pending = null;
    io.loading = false;
    io.busy = false;
    reset();
    conflicts.reset();
    $("logout").hidden = true;
    $("login-form").hidden = false;
    $("connection-label").textContent = "登录 Personal Hub";
    $("connection-help").textContent = "粘贴访问密钥。未确认操作和冲突候选会保留。";
    lock();
    notice(text);
  }

  async function activate(saved) {
    const own = await activateSync(io, access, saved, safeInteger, failure, syncSchema);
    if (saved.pending) io.pending = { ...saved.pending, own, durable: true };
    $("logout").hidden = false;
    $("login-form").hidden = true;
    connectionLabel();
    lock();
    if (!io.pending) await io.refresh({ sync: false });
    else notice("上次保存结果尚未确认，请先原样重试。", true);
  }

  async function rebuild() {
    const own = io.session;
    if (!own?.baseline || io.busy || io.accessing || io.pending || io.preparing || io.loading) return;
    io.busy = true;
    lock();
    try {
      notice("正在读取并确认所有类型的恢复基线…");
      await rebuildBaseline(io, access, own, safeInteger, failure, syncSchema);
      await io.refresh({ sync: false });
      notice("恢复基线已重建，可继续保存新的日程。");
    } finally {
      if (own === io.session) {
        io.busy = false;
        lock();
      }
    }
  }

  const endSession = (error) => disconnect(message(error));
  Object.assign(io, {
    api: createSyncApi(io, access, failure, endSession, { offline: timeOffline }),
    lock,
    disconnect,
    ...createPendingWrites(io, access, {
      failure,
      validReceipt: validTimeReceipt,
      canCommit: () => !io.preparing && !io.loading,
      async confirmed(result, item, refreshViews) {
        const refreshed = await (item.success ? item.success(result, refreshViews) : refreshViews());
        if (io.session !== item.own) return;
        notice(
          typeof refreshed === "string"
            ? refreshed
            : refreshed === false
              ? "已保存到服务器，但重新加载失败。请点击刷新数据。"
              : "已保存到服务器。",
          refreshed === false,
        );
      },
      rejected: conflict,
      show: showError,
      disconnect: endSession,
    }),
  });
  const conflicts = mountConflicts(io, { ...conflictConfig, openTodo });
  bindAccessControls(io, access, activate, on, showError);
  io.drafts = createDraftManager({ io, area: "time", show: notice });
  window.addEventListener("personal-hub-offline-change", () => { connectionLabel(); lock(); });
  on("baseline", "click", rebuild);
  on("retry", "click", io.sendPending);
  return io;
}
