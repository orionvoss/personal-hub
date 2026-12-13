import { $ } from "/assets/shared/dom.js";
import { createAccess, bindAccessControls } from "/assets/shared/access.js";
import { activateSync, rebuildBaseline } from "/assets/shared/sync.js";
import { createSyncApi, createPendingWrites } from "/assets/shared/requests.js";
import { syncSchema } from "/assets/domains.js";
import { validVaultReceipt } from "./snapshot.js";
const messages = {
  network: "连接失败。密文与未确认请求仍保留，请联网后原样重试。",
  unauthorized: "登录已失效，请重新输入访问密钥。",
  version_conflict: "此对象有并发修改，候选已保留。请打开密码库冲突，解锁后手动比较。",
  baseline_required: "请先完成同步基线。",
  offline_save_draft: "离线时请保存加密草稿，联网后明确提交。",
  offline_pending_requires_connection: "请联网后原样重试未确认请求。",
  sync_generation_mismatch: "服务器数据世代已变化；原密文草稿已保留，请明确重新接入。",
  sync_protocol_upgrade_required: "同步协议已升级，请更新网页外壳。",
};
export function failure(code, status = 0) {
  return Object.assign(new Error(messages[code] || "操作未完成：" + code), { code, status });
}
export function safe(n) {
  if (!Number.isSafeInteger(n) || n < 0) throw new Error("版本或序号超出网页可精确处理范围。");
  return n;
}
export function notice(text, error = false) {
  $("status").textContent = text;
  $("status").classList.toggle("error", error);
}
export const show = (error) => notice(error.message || "操作失败，请保留密文后重试。", true);
export function on(id, event, action) {
  $(id).addEventListener(event, (e) => {
    try {
      Promise.resolve(action(e)).catch(show);
    } catch (error) {
      show(error);
    }
  });
}
export function createVaultSession(callbacks) {
  const access = createAccess("vault");
  const io = {
    access,
    session: null,
    pending: null,
    busy: false,
    accessing: false,
    preparing: false,
  };
  function lock() {
    const busy = io.busy || io.accessing || io.preparing || io.session?.syncing;
    $("connect").disabled = busy;
    $("logout").disabled = busy;
    $("reconnect").disabled = busy;
    $("refresh").disabled = !io.session || busy || !!io.pending;
    $("pending").hidden = !io.writeResultUnknown();
    $("retry").disabled = !io.session || busy || io.session?.offline;
    $("baseline").hidden = !io.session?.baseline || !!io.session?.offline;
    $("baseline").disabled = busy || !!io.pending;
    callbacks.controls();
  }
  function disconnect(text = "已退出登录，密码库已锁定。本机密文草稿仍保留。") {
    callbacks.clearSecrets(text);
    io.session?.controller.abort();
    io.session = null;
    io.pending = null;
    io.busy = false;
    io.preparing = false;
    $("login-form").hidden = false;
    $("logout").hidden = true;
    callbacks.reset();
    lock();
    notice(text);
  }
  async function refresh({ sync = true } = {}) {
    const own = io.session;
    if (!own || io.busy || io.pending) return;
    io.busy = true;
    lock();
    try {
      try {
        if (sync) await io.sync?.();
      } catch (error) {
        if (own !== io.session || error.code !== "network" || !own.offline) throw error;
      }
      if (own !== io.session) return;
      await callbacks.refreshed();
      notice(
        own.offline
          ? "离线副本：登录尚未验证。只有加密保存的草稿可保留，联网后需明确提交。"
          : "密文已同步。条目只在本页解锁后显示。",
      );
    } finally {
      if (own === io.session) {
        io.busy = false;
        lock();
      }
    }
  }
  async function activate(saved, loginKey) {
    callbacks.clearSecrets("页面重新接入，密码库保持锁定。");
    const own = await activateSync(io, access, saved, safe, failure, syncSchema);
    if (saved.pending) io.pending = { ...saved.pending, own, durable: true };
    $("login-form").hidden = true;
    $("logout").hidden = false;
    lock();
    if (!own.offline && !own.syncIncomplete) await callbacks.afterLogin(own, loginKey);
    if (own !== io.session) return;
    await callbacks.refreshed();
    if (own !== io.session) return;
    if (io.pending) notice("上次密文提交结果尚未确认，请先原样重试。", true);
    else
      notice(
        own.offline
          ? "正在查看离线密文副本。登录未验证；可在本机解锁并保存加密草稿。"
          : "密码库已接入。条目只在本机解密。",
      );
  }
  Object.assign(io, {
    lock,
    disconnect,
    refresh,
    beforeLogout: () => callbacks.clearSecrets("正在退出，密码库已锁定。"),
    snapshotsChanged: (own) => callbacks.snapshotsChanged(own),
    api: createSyncApi(io, access, failure, (error) => disconnect(error.message)),
    ...createPendingWrites(io, access, {
      failure,
      validReceipt: validVaultReceipt,
      canCommit: () => !io.preparing && !io.session?.syncing,
      async confirmed(result, item, refreshViews) {
        await callbacks.confirmed(result, item);
        if (io.session !== item.own) return;
        await refreshViews();
        if (io.session === item.own) notice("密文提交已确认。", false);
      },
      rejected: (error, item) => callbacks.rejected(error, item),
      show,
      disconnect: (error) => disconnect(error.message),
    }),
  });
  bindAccessControls(io, access, activate, on, show);
  on("refresh", "click", refresh);
  on("reconnect-online", "click", () => io.reconnectOnline());
  on("retry", "click", io.sendPending);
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
