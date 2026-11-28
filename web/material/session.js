import { $, bindErrors } from "/assets/shared/dom.js";
import { createAccess, bindAccessControls } from "/assets/shared/access.js";
import { activateSync, rebuildBaseline } from "/assets/shared/sync.js";
import { createSyncApi, createPendingWrites } from "/assets/shared/requests.js";
import { syncSchema } from "/assets/domains.js";
import { validMaterialReceipt } from "./snapshot.js";
export const status = (text, error = false) => {
  $("status").textContent = text;
  $("status").classList.toggle("error", error);
};
export const show = (error) => status(error.message || "操作未完成。", true);
export const on = bindErrors(show);
const words = {
  network: "连接失败。结果未知的请求已保留，请原样重试；本机草稿不会自动提交。",
  unauthorized: "请重新登录。",
  version_conflict: "资料已有并发修改，请查看资料冲突并核对完整候选。",
  offline_unavailable: "文件上传下载需要联网，文字和元数据可保存为本机草稿。",
  material_blob_not_found: "文件内容不可用，请重新上传或恢复包含文件的备份。",
};
export const failure = (code, http = 0) =>
  Object.assign(new Error(words[code] || "操作未完成：" + code), { code, status: http });
const safe = (n) => {
  if (!Number.isSafeInteger(n) || n < 0) throw failure("invalid_sequence");
  return n;
};
export function createMaterialSession(callbacks) {
  const access = createAccess("material"),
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
    status("已退出。本机草稿仍保留，资料内容已从页面隐藏。");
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
    status(
      own.offline
        ? "离线本机副本，登录尚未验证。可编辑文字和文件元数据，文件字节需联网。"
        : io.pending
          ? "上次资料请求结果未知，请原样重试；不会自动提交本机草稿。"
          : "已接入。笔记、文件与书签可在这里整理。",
    );
  }
  Object.assign(io, {
    lock,
    disconnect,
    refresh,
    api: createSyncApi(io, access, failure, disconnect),
    ...createPendingWrites(io, access, {
      failure,
      validReceipt: validMaterialReceipt,
      canCommit: () => !io.preparing,
      async confirmed(result, item, refreshViews) {
        await callbacks.confirmed(result, item);
        if (io.session === item.own) await refreshViews();
        if (io.session === item.own) status("资料操作已确认。");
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
      "/materials/commands",
      "POST",
      { request_id: crypto.randomUUID(), material_id: id, base_version: version, operation },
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
    let response;
    try {
      response = await fetch(path, {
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
      throw failure(own.controller.signal.aborted ? "cancelled" : "network");
    }
    if (own !== io.session) throw failure("cancelled");
    if (response.status === 401) {
      await access.invalidateLocal("unauthorized");
      disconnect();
      throw failure("unauthorized", 401);
    }
    if (!response.ok) {
      let code = "material_file_unavailable";
      try {
        code = (await response.json()).error || code;
      } catch (_) {}
      throw failure(code, response.status);
    }
    return response;
  };
  on("refresh", "click", refresh);
  on("retry", "click", io.sendPending);
  on("reconnect-online", "click", () => io.reconnectOnline());
  on("baseline", "click", async () => {
    const own = io.session;
    if (!own || io.busy || io.pending) return;
    io.busy = true;
    io.lock();
    try {
      await rebuildBaseline(io, access, own, safe, failure, syncSchema);
      if (own === io.session) await callbacks.refreshed();
    } finally {
      if (own === io.session) {
        io.busy = false;
        io.lock();
      }
    }
  });
  window.addEventListener("personal-hub-offline-change", () => io.lock());
  return io;
}
