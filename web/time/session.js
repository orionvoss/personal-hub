// Day and calendar feature tickets stay on this page; one coordinator handles all writes.
import { $ } from "/assets/shared/dom.js";
import { activateModule } from "/assets/shared/sync.js";
import { bindAccessControls, createAccess } from "/assets/shared/access.js";
import { createPendingWrites, createSyncApi } from "/assets/shared/requests.js";
import { timeSync } from "./snapshot.js";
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
      ? "离线时仅可查看已缓存的内容。"
      : "所有模块共享登录状态。";
  }

  function lock() {
    const busy = io.busy || io.accessing;
    document.querySelectorAll("[data-write]").forEach((n) => {
      n.disabled = !io.session || busy || io.preparing || io.loading || !!io.pending;
    });
    for (const id of ["connect", "logout"]) $(id).disabled = busy;
    $("retry-panel").hidden = !io.writeResultUnknown();
    $("retry").disabled = busy || !io.session;
    lockFeatures();
    for (const id of ["save-project", "save-todo", "save-todo-repeat", "save-event"]) {
      if (io.session?.offline) $(id).disabled = true;
    }
    if (io.session?.offline) {
      for (const id of ["delete-event", "delete-todo", "delete-project", "delete-todo-repeat", "end-todo-repeat",
        "skip-todo", "materialize-todo-occurrence", "complete-todo-occurrence", "skip-todo-occurrence"])
        $(id).disabled = true;
      $("series-exceptions").querySelectorAll("[data-write]").forEach((button) => { button.disabled = true; });
    }
  }

  function disconnect(text = "已退出登录。未确认操作仍保存在此浏览器，重新登录后可核对和原样重试。") {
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
    $("logout").hidden = true;
    $("login-form").hidden = false;
    $("connection-label").textContent = "登录 Personal Hub";
    $("connection-help").textContent = "粘贴访问密钥。未确认操作会保留。";
    lock();
    notice(text);
  }

  async function activate(saved) {
    const own = await activateModule(io, access, saved, "time", timeSync, failure);
    if (saved.pending) io.pending = { ...saved.pending, own, durable: true };
    $("logout").hidden = false;
    $("login-form").hidden = true;
    connectionLabel();
    lock();
    if (!io.pending) await io.refresh({ sync: false });
    else notice("上次保存结果尚未确认，请先原样重试。", true);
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
  bindAccessControls(io, access, activate, on, showError);
  window.addEventListener("personal-hub-offline-change", () => { connectionLabel(); lock(); });
  on("retry", "click", io.sendPending);
  return io;
}
