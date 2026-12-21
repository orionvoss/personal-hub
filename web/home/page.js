import { readDisplayZone, saveDisplayZone } from "/assets/shared/preferences.js";
import { $, bindErrors } from "/assets/shared/dom.js";
import { createAccess, bindAccessControls } from "/assets/shared/access.js";
import { activateSync, rebuildBaseline } from "/assets/shared/sync.js";
import { createSyncApi } from "/assets/shared/requests.js";
import { syncSchema, homeOffline } from "/assets/domains.js";
import { createDashboard } from "./dashboard.js";
const status = (text, error = false) => {
    $("status").textContent = text;
    $("status").classList.toggle("error", error);
  },
  show = (error) => status(error.message, true),
  on = bindErrors(show);
const failure = (code, status = 0) =>
    Object.assign(
      new Error(
        { unauthorized: "请登录后搜索。", invalid_response: "服务器响应异常，请刷新重试。", network: "网络暂不可用，可打开已缓存的模块。" }[code] ||
          "操作未完成：" + code,
      ),
      { code, status },
    ),
  safe = (value) => {
    if (!Number.isSafeInteger(value) || value < 0) throw failure("invalid_sequence");
    return value;
  };
const access = createAccess("home"),
  io = { access, session: null, pending: null, busy: false, accessing: false, preparing: false };
const dashboard = createDashboard(io);
function lock() {
  const busy = io.busy || io.accessing || io.session?.syncing;
  for (const id of ["connect", "logout"]) $(id).disabled = busy;
  for (const id of ["refresh", "reconnect-online"]) $(id).disabled = !io.session || busy;
  $("zone-open").disabled = !io.session || io.session.offline || busy;
  $("sessions-open").disabled = $("zone-open").disabled;
  for (const id of ["hub-zone", "zone-local", "zone-save"]) $(id).disabled = $("zone-open").disabled;
  $("baseline").hidden = !io.session?.baseline || !!io.session?.offline;
  $("baseline").disabled = busy;
}
function disconnect() {
  $("sessions-dialog").close();
  $("sessions-list").replaceChildren();
  $("zone-dialog").close();
  dashboard.clear();
  io.session?.controller.abort();
  io.session = null;
  io.pending = null;
  io.busy = false;
  $("login-form").hidden = false;
  $("logout").hidden = true;
  lock();
  status("已退出，搜索结果已清除。");
}
async function activate(saved) {
  const own = await activateSync(io, access, saved, safe, failure, syncSchema);
  if (own !== io.session) return;
  $("login-form").hidden = true;
  $("logout").hidden = false;
  status(
    own.offline
      ? "离线首页 · 可导航到已缓存模块，登录尚未验证。"
      : "已登录。可打开模块或搜索已保存对象。",
  );
  lock();
  void dashboard.load();
}
async function refresh() {
  const own = io.session;
  if (!own || io.busy) return;
  io.busy = true;
  io.lock();
  try {
    await io.sync?.();
    if (own === io.session) await dashboard.load();
    if (own === io.session)
      status(own.offline ? "当前为离线首页，可导航到已缓存模块。" : "工作台同步状态已更新。");
  } finally {
    if (own === io.session) {
      io.busy = false;
      io.lock();
    }
  }
}
Object.assign(io, {
  lock,
  disconnect,
  refresh,
  api: createSyncApi(io, access, failure, disconnect, { offline: homeOffline }),
});
bindAccessControls(io, access, activate, on, show);
const localZone = Intl.DateTimeFormat().resolvedOptions().timeZone;
function showZone() {
  $("zone-name").textContent = "时区 · " + readDisplayZone();
}
function previewZone() {
  $("zone-preview").textContent = new Intl.DateTimeFormat("zh-CN", {
    timeZone: $("hub-zone").value, month: "long", day: "numeric", weekday: "short",
    hour: "2-digit", minute: "2-digit", hourCycle: "h23", timeZoneName: "shortOffset",
  }).format(new Date());
}
showZone();
on("hub-zone", "change", previewZone);
window.addEventListener("personal-hub-display-zone", () => {
  showZone();
  if (!io.busy && !io.accessing) void dashboard.load();
});
on("zone-open", "click", () => {
  const current = readDisplayZone();
  const zones = new Set([current, localZone, "Asia/Hong_Kong", "Asia/Shanghai", "Asia/Tokyo",
    "Europe/London", "America/New_York", "America/Los_Angeles", "UTC", ...Intl.supportedValuesOf("timeZone")]);
  $("hub-zone").replaceChildren(...[...zones].map((zone) => new Option(zone, zone)));
  $("hub-zone").value = current;
  previewZone();
  $("zone-error").textContent = "";
  $("zone-dialog").showModal();
});
on("zone-close", "click", () => $("zone-dialog").close());
on("zone-local", "click", () => { $("hub-zone").value = localZone; previewZone(); $("hub-zone").focus(); });
on("zone-form", "submit", async (event) => {
  event.preventDefault();
  const own = io.session, time_zone = $("hub-zone").value;
  if (!own || own.offline || io.busy) return;
  if (time_zone === readDisplayZone()) return $("zone-dialog").close();
  io.busy = true;
  io.lock();
  try {
    const result = await io.api("/settings/time-zone", "POST", { time_zone });
    if (own !== io.session) return;
    if (!saveDisplayZone(result.time_zone)) throw failure("invalid_response");
    $("zone-dialog").close();
    await dashboard.load();
  } catch (error) {
    if (own !== io.session) return;
    const message = error.code === "unknown_time_zone" ? "此时区不可用，请重新选择。" : error.message;
    if ($("zone-dialog").open) $("zone-error").textContent = message;
    else show(error);
  } finally {
    if (own === io.session) { io.busy = false; io.lock(); }
  }
});
on("refresh", "click", refresh);
on("reconnect-online", "click", () => io.reconnectOnline());
on("baseline", "click", async () => {
  const own = io.session;
  if (!own || io.busy) return;
  io.busy = true;
  io.lock();
  try {
    await rebuildBaseline(io, access, own, safe, failure, syncSchema);
    if (own === io.session) status("同步基线已确认。");
  } finally {
    if (own === io.session) {
      io.busy = false;
      io.lock();
    }
  }
});
window.addEventListener("personal-hub-offline-change", () => io.lock());
io.lock();

on("sessions-open", "click", async () => {
  const own = io.session;
  if (!own || own.offline) return;
  const dialog = $("sessions-dialog"), list = $("sessions-list"), error = $("sessions-error");
  list.textContent = "正在读取会话…";
  error.textContent = "";
  dialog.showModal();
  try {
    const { sessions } = await io.api("/auth/sessions");
    if (own !== io.session || !dialog.open) return;
    list.replaceChildren();
    for (const session of sessions) {
      const row = document.createElement("p");
      const type = session.program ? "程序" : "浏览器";
      const date = (seconds) => new Date(seconds * 1000).toLocaleString("zh-CN");
      row.textContent = type + " · 登录于 " + date(session.created_at) + " · 最近活动 " + date(session.last_seen);
      if (session.current) row.append("（当前会话）");
      else {
        const button = document.createElement("button");
        button.textContent = "撤销";
        button.addEventListener("click", async () => {
          button.disabled = true;
          error.textContent = "";
          try {
            await io.api("/auth/sessions/revoke", "POST", { id: session.id }, own);
            row.remove();
          } catch (cause) {
            button.disabled = false;
            error.textContent = cause.message;
          }
        });
        row.append(" ", button);
      }
      list.append(row);
    }
  } catch (cause) {
    list.replaceChildren();
    error.textContent = cause.message;
  }
});
