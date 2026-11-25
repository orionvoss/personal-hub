import { $, node, bindErrors } from "/assets/shared/dom.js";
import { createAccess, bindAccessControls } from "/assets/shared/access.js";
import { activateSync, rebuildBaseline } from "/assets/shared/sync.js";
import { createSyncApi } from "/assets/shared/requests.js";
import { syncSchema, homeOffline, referenceKinds, searchReferences } from "/assets/domains.js";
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
        { unauthorized: "请登录后搜索。", network: "网络暂不可用，可打开已缓存的模块。" }[code] ||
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
let searchSerial = 0;
function lock() {
  const busy = io.busy || io.accessing || io.session?.syncing;
  for (const id of ["connect", "logout", "reconnect"]) $(id).disabled = busy;
  for (const id of ["refresh", "reconnect-online"]) $(id).disabled = !io.session || busy;
  for (const id of ["search-kind", "search-query", "search-submit"])
    $(id).disabled = !io.session || io.session.offline || busy;
  $("baseline").hidden = !io.session?.baseline || !!io.session?.offline;
  $("baseline").disabled = busy;
  if (io.session?.offline)
    $("search-state").textContent = "当前离线，服务器搜索不可用。可通过侧栏进入已缓存的模块。";
}
function disconnect() {
  searchSerial++;
  dashboard.clear();
  io.session?.controller.abort();
  io.session = null;
  io.pending = null;
  io.busy = false;
  $("login-form").hidden = false;
  $("logout").hidden = true;
  $("search-query").value = "";
  $("search-results").replaceChildren();
  $("search-state").textContent = "登录并联网后可搜索。";
  lock();
  status("已退出，搜索结果已清除。各模块本机草稿仍保留。");
}
async function activate(saved) {
  const own = await activateSync(io, access, saved, safe, failure, syncSchema);
  if (own !== io.session) return;
  $("login-form").hidden = true;
  $("logout").hidden = false;
  $("search-results").replaceChildren();
  $("search-state").textContent = own.offline ? "当前离线，服务器搜索不可用。" : "输入关键词搜索，或选择一种类型浏览前 20 项。";
  status(
    own.offline
      ? "离线首页 · 可导航到已缓存模块，登录尚未验证。"
      : "已登录。可打开模块或搜索已保存对象。",
  );
  lock();
  await dashboard.load();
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
on("search-form", "submit", async (event) => {
  event.preventDefault();
  const own = io.session;
  if (!own || own.offline || io.busy || io.accessing) return;
  const ticket = ++searchSerial;
  io.busy = true;
  io.lock();
  $("search-state").textContent = "正在搜索…";
  try {
    const result = await searchReferences(io, {
      kind: $("search-kind").value,
      q: $("search-query").value,
    });
    if (own !== io.session || ticket !== searchSerial) return;
    $("search-results").replaceChildren();
    for (const item of result.items) {
      const row = node("li"),
        link = node("a", item.title || "未命名对象");
      link.href = item.href;
      row.append(link, node("p", referenceKinds[item.kind] + " · " + item.detail));
      $("search-results").append(row);
    }
    $("search-state").textContent = result.has_more
      ? "显示前 20 项，请增加关键词或限定类型。"
      : result.items.length
        ? "找到 " + result.items.length + " 项；打开仅查看对象，不执行业务操作。"
        : "没有匹配对象。";
  } catch (error) {
    if (own === io.session && ticket === searchSerial)
      $("search-state").textContent = error.message;
  } finally {
    if (own === io.session) {
      io.busy = false;
      io.lock();
    }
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
