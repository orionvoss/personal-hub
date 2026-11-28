import { $, bindErrors } from "/assets/shared/dom.js";
import { createAccess, bindAccessControls } from "/assets/shared/access.js";
import { activateSync, rebuildBaseline } from "/assets/shared/sync.js";
import { createSyncApi, createPendingWrites } from "/assets/shared/requests.js";
import { syncSchema } from "/assets/domains.js";
import { validMailReceipt } from "./snapshot.js";
export const status = (text, error = false) => {
  $("status").textContent = text;
  $("status").classList.toggle("error", error);
};
export const show = (error) => status(error.message || "操作未完成。", true);
export const on = bindErrors(show);
const words = {
  network: "连接失败，Hub 未确认请求仍保留。同步结果请查看同步记录。",
  unauthorized: "请重新登录。",
  version_conflict: "保存有并发修改，请查看邮件冲突，候选均已保留。",
  mail_account_not_ready: "邮箱尚未授权或已停用。",
  mail_source_changed: "原邮箱副本已变化，请刷新后重新核对。",
  mail_capability_unavailable: "此来源邮箱不支持该操作。",
  offline_unavailable: "此操作需要联网。",
  mail_content_not_cached: "此版本正文尚未在本机缓存，请联网读取。",
};
export const failure = (code, http = 0) =>
  Object.assign(new Error(words[code] || "操作未完成：" + code), { code, status: http });
const safe = (n) => {
  if (!Number.isSafeInteger(n) || n < 0) throw failure("invalid_sequence");
  return n;
};
export function createMailSession(callbacks) {
  const access = createAccess("mail"),
    io = { access, session: null, pending: null, busy: false, accessing: false, preparing: false };
  function lock() {
    const busy = io.busy || io.accessing || io.preparing || io.session?.syncing;
    for (const id of ["connect", "logout", "reconnect"]) $(id).disabled = busy;
    $("refresh").disabled = !io.session || busy || !!io.pending;
    $("reconnect-online").disabled = !io.session || busy;
    $("pending").hidden = !io.pending;
    $("retry").disabled = !io.session || busy || io.session?.offline;
    $("baseline").hidden = !io.session?.baseline || !!io.session?.offline;
    $("baseline").disabled = busy || !!io.pending;
    callbacks.controls();
    io.drafts?.refresh();
  }
  function disconnect() {
    io.drafts?.autoSave();
    io.session?.controller.abort();
    io.session = null;
    io.pending = null;
    io.busy = false;
    io.preparing = false;
    callbacks.reset();
    $("login-form").hidden = false;
    $("logout").hidden = true;
    lock();
    status("已退出，邮件内容已隐藏。");
  }
  async function refresh({ sync = true } = {}) {
    const own = io.session;
    if (!own || io.busy || io.pending) return;
    io.busy = true;
    lock();
    try {
      try {
        if (sync) await io.sync?.();
      } catch (e) {
        if (own !== io.session || !own.offline || e.code !== "network") throw e;
      }
      if (own === io.session) await callbacks.refreshed();
    } finally {
      if (own === io.session) {
        io.busy = false;
        lock();
      }
    }
  }
  async function activate(saved) {
    callbacks.reset();
    const own = await activateSync(io, access, saved, safe, failure, syncSchema);
    if (saved.pending) io.pending = { ...saved.pending, own, durable: true };
    $("login-form").hidden = true;
    $("logout").hidden = false;
    await callbacks.refreshed();
    if (own !== io.session) return;
    lock();
    if (!callbacks.activated?.())
      status(
        own.offline
          ? "离线本机副本，登录尚未验证。可保存本地整理；正文仅限已缓存版本，附件需联网。"
          : io.pending
            ? "上次 Hub 操作结果未知，请按原请求核对。"
            : "已接入，可以阅读或同步邮件。",
      );
  }
  Object.assign(io, {
    lock,
    disconnect,
    refresh,
    api: createSyncApi(io, access, failure, disconnect),
    ...createPendingWrites(io, access, {
      failure,
      validReceipt: validMailReceipt,
      canCommit: () => !io.preparing,
      async confirmed(result, item, refreshViews) {
        await callbacks.confirmed?.(result, item);
        if (io.session === item.own) await refreshViews();
        if (io.session === item.own) status("操作已保存到 Hub。");
      },
      rejected: (error) => callbacks.rejected(error),
      show,
      disconnect,
    }),
  });
  bindAccessControls(io, access, activate, on, show);
  io.available = () =>
    !!io.session &&
    !io.busy &&
    !io.accessing &&
    !io.preparing &&
    !io.pending &&
    !io.session.syncing &&
    !io.session.syncIncomplete;
  io.online = () => io.available() && !io.session.offline && !io.session.baseline;
  io.command = (id, version, operation, draft) =>
    io.commit(
      "/mail/commands",
      "POST",
      { request_id: crypto.randomUUID(), mail_object_id: id, base_version: version, operation },
      undefined,
      draft,
    );
  io.binary = async (path, { method = "GET", body } = {}) => {
    const own = io.session;
    if (!own || own.offline) throw failure("offline_unavailable");
    await access.assertAccess();
    if (own !== io.session) throw failure("cancelled");
    const headers = {
      ...access.headers(own.clientId),
      "X-Personal-Hub-Generation": own.generation,
      "X-Personal-Hub-Sync-Protocol": "16",
    };
    if (body) headers["Content-Type"] = "application/octet-stream";
    let r;
    try {
      r = await fetch(path, {
        method,
        headers,
        body,
        credentials: "same-origin",
        mode: "same-origin",
        redirect: "error",
        cache: "no-store",
        signal: own.controller.signal,
      });
    } catch (_) {
      throw failure("network");
    }
    if (own !== io.session) throw failure("cancelled");
    if (r.status === 401) {
      await access.invalidateLocal("unauthorized");
      disconnect();
      throw failure("unauthorized", 401);
    }
    if (!r.ok) throw failure("mail_file_unavailable", r.status);
    return r;
  };
  on("refresh", "click", refresh);
  on("retry", "click", io.sendPending);
  on("reconnect-online", "click", () => io.reconnectOnline());
  on("baseline", "click", async () => {
    const own = io.session;
    if (!own || io.busy || io.pending) return;
    io.busy = true;
    lock();
    try {
      await rebuildBaseline(io, access, own, safe, failure, syncSchema);
      await callbacks.refreshed();
    } finally {
      if (own === io.session) {
        io.busy = false;
        lock();
      }
    }
  });
  window.addEventListener("personal-hub-offline-change", lock);
  return io;
}
