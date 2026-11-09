// Day and calendar feature tickets stay on this page; one coordinator handles all writes.
import { $ } from "/assets/shared/dom.js";
import { activateSync, rebuildBaseline } from "/assets/shared/sync.js";
import { bindAccessControls, createAccess } from "/assets/shared/access.js";
import { createPendingWrites, createSyncApi } from "/assets/shared/requests.js";
import { mountConflicts } from "/assets/shared/conflicts.js";
import { ApiFailure, safeInteger, message, notice, showError, on } from "./ui.js";

export function createTimeSession({ reset, lockFeatures, refresh, conflict }) {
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

  function lock() {
    const busy = io.busy || io.accessing;
    document.querySelectorAll("[data-write]").forEach((n) => {
      n.disabled = !io.session || io.session.baseline || busy || io.preparing || io.loading || !!io.pending;
    });
    for (const id of ["connect", "logout", "reconnect"]) $(id).disabled = busy;
    $("retry-panel").hidden = !io.pending;
    $("retry").disabled = busy || !io.session;
    $("baseline").hidden = !io.session || !io.session.baseline;
    $("baseline").disabled = busy || io.preparing || io.loading || !!io.pending;
    lockFeatures();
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
    conflicts.reset();
    $("logout").hidden = true;
    $("login-form").hidden = false;
    for (const id of ["login-username", "login-password"]) $(id).parentElement.hidden = false;
    $("connect").hidden = false;
    $("connection-label").textContent = "登录 Personal Hub";
    $("connection-help").textContent = "使用你的账号密码。未确认操作和冲突候选会保留。";
    lock();
    notice(text);
  }

  async function activate(saved) {
    const own = await activateSync(io, access, saved, safeInteger, failure);
    if (saved.pending) io.pending = { ...saved.pending, own, durable: true };
    $("logout").hidden = false;
    for (const id of ["login-username", "login-password"]) $(id).parentElement.hidden = true;
    $("connect").hidden = true;
    $("connection-label").textContent = "已登录 Personal Hub";
    $("connection-help").textContent = "日程使用独立同步进度。账号登录状态可跨页面保持。";
    lock();
    if (!io.pending) await io.refresh();
    else notice("上次保存结果尚未确认，请先原样重试。", true);
  }

  async function rebuild() {
    const own = io.session;
    if (!own?.baseline || io.busy || io.accessing || io.pending || io.preparing || io.loading) return;
    io.busy = true;
    lock();
    try {
      notice("正在读取并确认所有类型的恢复基线…");
      await rebuildBaseline(io, access, own, safeInteger, failure);
      await io.refresh();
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
    api: createSyncApi(io, access, failure, endSession),
    lock,
    disconnect,
    ...createPendingWrites(io, access, {
      failure,
      canCommit: () => !io.preparing && !io.loading,
      async confirmed(result, item) {
        const refreshed = await (item.success ? item.success(result) : io.refresh());
        if (io.session !== item.own) return;
        notice(
          typeof refreshed === "string"
            ? refreshed
            : refreshed === false
              ? "已保存，但重新加载失败。请点击刷新数据。"
              : "已保存。",
          refreshed === false,
        );
      },
      rejected: conflict,
      show: showError,
      disconnect: endSession,
    }),
  });
  const conflicts = mountConflicts(io);
  bindAccessControls(io, access, activate, on, showError);
  on("baseline", "click", rebuild);
  on("retry", "click", io.sendPending);
  return io;
}
