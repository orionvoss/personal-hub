import { $, bindErrors } from "/assets/shared/dom.js";
import { createAccess, bindAccessControls } from "/assets/shared/access.js";
import { createSyncApi, requestJSON } from "/assets/shared/requests.js";
import { renderOverview } from "./overview.js";
import { renderDetailView } from "./detail.js";
import { renderCompareView } from "./compare.js";
import { renderBillingView } from "./billing.js";
import { renderSettingsView } from "./settings.js";
import { bindDialogControls, clearAllDialogs, openEnrollDialog, openServerDialog } from "./dialogs.js";

const status = (text, error = false) => {
  $("status").textContent = text;
  $("status").classList.toggle("error", error);
};

let noticeTimer = null;
const notice = (text, error = false) => {
  if (noticeTimer) {
    clearTimeout(noticeTimer);
    noticeTimer = null;
  }
  const el = $("probe-notice");
  if (!text) {
    el.hidden = true;
    el.textContent = "";
    el.classList.remove("error");
    return;
  }
  el.textContent = text;
  el.classList.toggle("error", error);
  el.hidden = false;
  if (!error) {
    noticeTimer = setTimeout(() => {
      noticeTimer = null;
      if ($("probe-notice").textContent === text) notice("");
    }, 6000);
  }
};
const show = (error) => {
  if (error?.aborted) return;
  status(error.message, true);
  notice(error.message, true);
};
const on = bindErrors(show);

const failure = (code, statusCode = 0) =>
  Object.assign(
    new Error(
      {
        unauthorized: "请登录后查看探针面板。",
        invalid_response: "服务器响应异常，请刷新重试。",
        network: "网络暂不可用，请检查连接后重试。",
        server_not_found: "未找到该服务器。",
        server_already_exists: "该服务器 ID 已存在。",
        invalid_price: "价格格式无效（支持最多 4 位小数）。",
        invalid_date: "日期格式无效（应为 YYYY-MM-DD）。",
        invalid_currency: "币种应为 3 位字母代码（如 USD / CNY）。",
        invalid_collection_interval: "采集间隔超出允许范围。",
        speedtest_confirmation_required: "必须确认流量消耗才能发起手动测速。",
        speedtest_already_running: "该服务器已有测速任务正在进行，请等待完成或先取消。",
        probe_db_unavailable: "探针数据库异常（日程、记账、资料、邮件、密码库仍正常运行），请查看服务端日志或使用 personal-hubctl probe-restore 恢复。",
        probe_key_unavailable: "探针密钥 .probe.key 异常，无法保存或解密第三方 API Key，请检查文件权限 (0600) 及备份。",
      }[code] || "操作未完成：" + code,
    ),
    { code, status: statusCode },
  );

const access = createAccess("probe");
const io = { access, session: null, pending: null, busy: false, accessing: false, preparing: false };

const state = {
  view: "overview", // overview | detail | compare | billing | settings
  statusFilter: "all",
  group: "",
  sort: "order",
  savedScrollY: 0,
  selectedServerId: null,
  detailTab: "summary",
  metricsRange: "24h",
  netRange: "24h",
  compareIds: new Set(),
  compareTouched: false,
  overviewData: null,
  detailData: null,
};

let viewReqSeq = 0;
let viewAbort = null;
let detailReqSeq = 0;
let detailAbort = null;

function nextViewSignal() {
  viewAbort?.abort();
  viewAbort = new AbortController();
  return { seq: ++viewReqSeq, signal: viewAbort.signal };
}

function nextDetailSignal() {
  detailAbort?.abort();
  detailAbort = new AbortController();
  return { seq: ++detailReqSeq, signal: detailAbort.signal };
}

async function probeApi(path, method = "GET", body, externalSignal) {
  const own = io.session;
  if (!own) throw failure("unauthorized", 401);
  await access.assertAccess();
  const headers = access.headers(own.clientId);
  if (body !== undefined) headers["Content-Type"] = "application/json";

  const linked = new AbortController();
  const onAbort = () => linked.abort();
  if (own.controller.signal.aborted || externalSignal?.aborted) {
    throw Object.assign(new Error("cancelled"), { aborted: true });
  }
  own.controller.signal.addEventListener("abort", onAbort, { once: true });
  externalSignal?.addEventListener("abort", onAbort, { once: true });

  try {
    return await requestJSON(path, { method, headers, body, signal: linked.signal }, failure);
  } catch (err) {
    if (linked.signal.aborted || err?.name === "AbortError" || err?.code === "cancelled") {
      throw Object.assign(new Error("cancelled"), { aborted: true });
    }
    if (err.code === "unauthorized" || err.status === 401) {
      await access.invalidateLocal("unauthorized");
      disconnect();
    }
    throw err;
  } finally {
    own.controller.signal.removeEventListener("abort", onAbort);
    externalSignal?.removeEventListener("abort", onAbort);
  }
}

function lock() {
  const busy = io.busy || io.accessing;
  for (const id of ["connect", "logout", "reconnect"]) $(id).disabled = busy;
  for (const id of ["refresh", "reconnect-online", "probe-add-btn"]) $(id).disabled = !io.session || busy;
  $("baseline").hidden = true;
}

function resetState() {
  state.view = "overview";
  state.statusFilter = "all";
  state.group = "";
  state.sort = "order";
  state.savedScrollY = 0;
  state.selectedServerId = null;
  state.detailTab = "summary";
  state.metricsRange = "24h";
  state.netRange = "24h";
  state.compareIds = new Set();
  state.compareTouched = false;
  state.overviewData = null;
  state.detailData = null;
}

function clearSessionUi() {
  viewReqSeq++;
  detailReqSeq++;
  viewAbort?.abort();
  viewAbort = null;
  detailAbort?.abort();
  detailAbort = null;
  clearAllDialogs();
  resetState();
  $("probe-cards").replaceChildren();
  $("detail-body").replaceChildren();
  $("view-compare").replaceChildren();
  $("view-billing").replaceChildren();
  $("view-settings").replaceChildren();
  $("detail-name").textContent = "服务器";
  $("detail-subtitle").textContent = "";
  $("detail-server-switch").replaceChildren();
  $("probe-group-filter").replaceChildren(new Option("全部分组", ""));
  $("probe-group-filter").value = "";
  $("probe-sort").value = "order";
  $("probe-overview-note").textContent = "";
  $("count-total").textContent = "0";
  $("count-online").textContent = "0";
  $("count-offline").textContent = "0";
  $("probe-empty").hidden = true;
  switchView("overview");
  notice("");
}

function disconnect() {
  io.session?.controller.abort();
  io.session = null;
  io.busy = false;
  $("login-form").hidden = false;
  $("logout").hidden = true;
  clearSessionUi();
  lock();
  status("已退出登录。");
}

function switchView(nextView) {
  state.view = nextView;
  for (const name of ["overview", "detail", "compare", "billing", "settings"]) {
    $("view-" + name).hidden = name !== nextView;
  }
  $("probe-filter-row").hidden = nextView !== "overview";
  $("probe-counts").hidden = nextView === "detail";
  for (const btn of document.querySelectorAll("[data-probe-view]")) {
    const active = btn.dataset.probeView === (nextView === "detail" ? "overview" : nextView);
    btn.setAttribute("aria-selected", String(active));
  }
}

async function loadOverview() {
  const own = io.session;
  const { seq, signal } = nextViewSignal();
  const data = await probeApi("/probe/api/overview", "GET", undefined, signal);
  if (seq !== viewReqSeq || io.session !== own || state.view !== "overview") return;
  state.overviewData = data;
  renderOverview(data, state, (serverId) => openDetail(serverId));
  if (data.health && !data.health.key_ok && $("probe-notice").hidden) {
    notice("提示：探针密钥 .probe.key 异常或与已保存密钥不匹配，请在「探针设置」检查。", true);
  }
}

async function openDetail(serverId, keepTab = true) {
  if (state.view === "overview") {
    state.savedScrollY = window.scrollY;
  }
  notice("");
  state.selectedServerId = serverId;
  state.detailData = null;
  if (!keepTab) state.detailTab = "summary";
  switchView("detail");
  $("detail-body").replaceChildren();
  window.scrollTo({ top: 0, behavior: "instant" });
  await loadDetail();
}

async function loadDetail() {
  const own = io.session;
  const id = state.selectedServerId;
  if (!id || !own) return;
  const { seq, signal } = nextDetailSignal();
  const reqTab = state.detailTab;
  const reqMetricsRange = state.metricsRange;
  const reqNetRange = state.netRange;

  if (!state.overviewData) {
    const ov = await probeApi("/probe/api/overview", "GET", undefined, signal);
    if (seq !== detailReqSeq || io.session !== own || state.view !== "detail" || state.selectedServerId !== id) return;
    state.overviewData = ov;
  }
  const [detail, metricsSeries, netQuality] = await Promise.all([
    probeApi(`/probe/api/servers/${encodeURIComponent(id)}`, "GET", undefined, signal),
    probeApi(`/probe/api/servers/${encodeURIComponent(id)}/metrics?range=${reqMetricsRange}`, "GET", undefined, signal),
    probeApi(`/probe/api/servers/${encodeURIComponent(id)}/net-quality?range=${reqNetRange}`, "GET", undefined, signal),
  ]);
  if (seq !== detailReqSeq || io.session !== own || state.view !== "detail" || state.selectedServerId !== id) return;

  state.detailData = detail;
  renderDetailView({
    detail,
    metricsSeries,
    netQuality,
    activeTab: state.detailTab || reqTab,
    metricsRange: reqMetricsRange,
    netRange: reqNetRange,
    allServers: state.overviewData?.servers || [],
    actions: {
      onMetricsRange: async (r) => { state.metricsRange = r; await loadDetailSafe(); },
      onNetRange: async (r) => { state.netRange = r; await loadDetailSafe(); },
      triggerTask: async (task, extra = {}) => {
        const res = await probeApi(`/probe/api/servers/${encodeURIComponent(id)}/tasks`, "POST", { task, ...extra });
        notice(`已提交检测任务：${res.task_id}`);
        await loadDetailSafe();
      },
      cancelTask: async (taskId) => {
        await probeApi(`/probe/api/servers/${encodeURIComponent(id)}/tasks/${encodeURIComponent(taskId)}/cancel`, "POST", {});
        notice(`已请求取消任务：${taskId}`);
        await loadDetailSafe();
      },
      refreshIpQuality: async () => {
        const res = await probeApi(`/probe/api/servers/${encodeURIComponent(id)}/ip-quality/refresh`, "POST", {});
        notice(res.started_families?.length ? `已在主服务器发起 IPv${res.started_families.join("/")} 质量查询` : "当前无可用公网 IP 或查询已在进行中");
      },
      openSpeedtest: () => {
        document.getElementById("speedtest-error").textContent = "";
        document.getElementById("speedtest-dialog").showModal();
      },
    },
  });
}

async function loadDetailSafe() {
  try {
    await loadDetail();
  } catch (err) {
    show(err);
  }
}

async function loadCompare() {
  const own = io.session;
  const { seq, signal } = nextViewSignal();
  if (!state.overviewData) {
    const ov = await probeApi("/probe/api/overview", "GET", undefined, signal);
    if (seq !== viewReqSeq || io.session !== own || state.view !== "compare") return;
    state.overviewData = ov;
  }
  const allServers = state.overviewData.servers || [];
  let data = { servers: [] };
  if (!state.compareTouched || state.compareIds.size > 0) {
    const query = state.compareIds.size ? `?ids=${encodeURIComponent([...state.compareIds].join(","))}` : "";
    data = await probeApi("/probe/api/compare" + query, "GET", undefined, signal);
    if (seq !== viewReqSeq || io.session !== own || state.view !== "compare") return;
  }
  renderCompareView($("view-compare"), data, allServers, state.compareIds, state.compareTouched, async (id, checked) => {
    if (!state.compareTouched) {
      state.compareTouched = true;
      state.compareIds = new Set(allServers.map((s) => s.id));
    }
    if (checked) state.compareIds.add(id);
    else state.compareIds.delete(id);
    try { await loadCompare(); } catch (err) { show(err); }
  });
}

async function loadBilling() {
  const own = io.session;
  const { seq, signal } = nextViewSignal();
  const data = await probeApi("/probe/api/billing", "GET", undefined, signal);
  if (seq !== viewReqSeq || io.session !== own || state.view !== "billing") return;
  renderBillingView($("view-billing"), data, async (id) => {
    const det = await probeApi(`/probe/api/servers/${encodeURIComponent(id)}`);
    if (io.session === own && state.view === "billing") {
      openServerDialog({ ...det.server, billing: det.server.billing });
    }
  });
}

async function loadSettings() {
  const own = io.session;
  const { seq, signal } = nextViewSignal();
  const data = await probeApi("/probe/api/settings", "GET", undefined, signal);
  if (seq !== viewReqSeq || io.session !== own || state.view !== "settings") return;
  renderSettingsView($("view-settings"), data, {
    onSaveConfig: async (cfg) => {
      const res = await probeApi("/probe/api/settings", "PUT", cfg);
      notice(`采集设置已保存（配置版本 v${res.config_version}）`);
      await loadSettings();
    },
    onSaveApiKey: async (provider, apiKey) => {
      const res = await probeApi("/probe/api/api-keys", "PUT", { provider, api_key: apiKey });
      notice(`已加密保存 ${provider} API Key (${res.hint})`);
      await loadSettings();
    },
    onDeleteApiKey: async (provider) => {
      await probeApi(`/probe/api/api-keys/${encodeURIComponent(provider)}`, "DELETE");
      notice(`已清除 ${provider} API Key`);
      await loadSettings();
    },
    onPrune: async (days) => {
      const res = await probeApi("/probe/api/maintenance/prune", "POST", { older_than_days: days });
      notice(`已清理 ${res.deleted_rows} 条早于 ${days} 天的历史记录`);
      await loadSettings();
    },
  });
}

async function refreshCurrent() {
  if (!io.session || io.busy) return;
  io.busy = true;
  io.lock();
  try {
    if (state.view === "overview") await loadOverview();
    else if (state.view === "detail") await loadDetail();
    else if (state.view === "compare") await loadCompare();
    else if (state.view === "billing") await loadBilling();
    else if (state.view === "settings") await loadSettings();
    status("探针数据已更新。");
  } catch (err) {
    show(err);
  } finally {
    io.busy = false;
    io.lock();
  }
}

async function silentRefresh() {
  if (document.hidden || !io.session || io.busy || document.querySelector("dialog[open]")) return;
  try {
    if (state.view === "overview") await loadOverview();
    else if (state.view === "detail") await loadDetail();
  } catch (err) {
    if (!err?.aborted) status(err.message, true);
  }
}

async function activate(saved) {
  // Probe uses its own probe.sqlite3 and does NOT run 5-module sync baseline pulls.
  const own = {
    clientId: saved.client.id,
    generation: saved.generation,
    controller: new AbortController(),
    offline: false,
    baseline: false,
    syncing: false,
  };
  io.session = own;
  if (!own.generation) {
    try {
      const info = await io.api("/devices/me", "GET", undefined, own, true);
      if (own === io.session && typeof info?.sync_generation === "string") {
        own.generation = info.sync_generation;
      }
    } catch {
      // Search remains optional if device discovery fails transiently.
    }
  }
  if (own !== io.session) return;
  $("login-form").hidden = true;
  $("logout").hidden = false;
  status("已连接探针面板。");
  lock();
  await refreshCurrent();
}

Object.assign(io, {
  lock,
  disconnect,
  beforeLogout: clearSessionUi,
  refresh: refreshCurrent,
  api: createSyncApi(io, access, failure, disconnect),
});
bindAccessControls(io, access, activate, on, show);

// Toolbar navigation
for (const btn of document.querySelectorAll("[data-probe-view]")) {
  btn.addEventListener("click", async () => {
    const v = btn.dataset.probeView;
    switchView(v);
    notice("");
    await refreshCurrent();
  });
}

for (const pill of document.querySelectorAll("[data-status-filter]")) {
  pill.addEventListener("click", () => {
    state.statusFilter = pill.dataset.statusFilter;
    if (state.overviewData) renderOverview(state.overviewData, state, (id) => openDetail(id));
  });
}

on("probe-group-filter", "change", () => {
  state.group = $("probe-group-filter").value;
  if (state.overviewData) renderOverview(state.overviewData, state, (id) => openDetail(id));
});

on("probe-sort", "change", () => {
  state.sort = $("probe-sort").value;
  if (state.overviewData) renderOverview(state.overviewData, state, (id) => openDetail(id));
});

on("probe-add-btn", "click", () => openServerDialog(null));
on("refresh", "click", refreshCurrent);
on("reconnect-online", "click", () => io.reconnectOnline());

on("detail-back", "click", async () => {
  notice("");
  detailReqSeq++;
  detailAbort?.abort();
  switchView("overview");
  await loadOverview();
  requestAnimationFrame(() => window.scrollTo({ top: state.savedScrollY, behavior: "instant" }));
});

on("detail-server-switch", "change", async () => {
  const nextId = $("detail-server-switch").value;
  if (nextId) await openDetail(nextId, true);
});

const detailTabButtons = [...document.querySelectorAll("[data-detail-tab]")];
for (const btn of detailTabButtons) {
  btn.addEventListener("click", async () => {
    state.detailTab = btn.dataset.detailTab;
    await loadDetailSafe();
  });
  btn.addEventListener("keydown", async (event) => {
    const idx = detailTabButtons.indexOf(btn);
    const next = {
      ArrowRight: (idx + 1) % detailTabButtons.length,
      ArrowLeft: (idx + detailTabButtons.length - 1) % detailTabButtons.length,
      Home: 0,
      End: detailTabButtons.length - 1,
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    const target = detailTabButtons[next];
    state.detailTab = target.dataset.detailTab;
    target.focus();
    await loadDetailSafe();
  });
}

on("detail-edit-btn", "click", () => {
  if (state.detailData?.server) openServerDialog(state.detailData.server);
});

on("detail-enroll-btn", "click", async () => {
  if (!state.selectedServerId) return;
  const res = await probeApi(`/probe/api/servers/${encodeURIComponent(state.selectedServerId)}/enrollment`, "POST", {});
  openEnrollDialog(res);
});

on("detail-revoke-btn", "click", async () => {
  if (!state.selectedServerId) return;
  if (!confirm("确定撤销此服务器 Agent 凭据？撤销后将立即拒绝其上报。")) return;
  await probeApi(`/probe/api/servers/${encodeURIComponent(state.selectedServerId)}/revoke`, "POST", {});
  notice("已撤销 Agent 凭据。");
  await loadDetailSafe();
});

on("detail-delete-btn", "click", async () => {
  if (!state.selectedServerId) return;
  if (!confirm("确定移除此服务器及其所有探针历史数据？")) return;
  const deletedId = state.selectedServerId;
  await probeApi(`/probe/api/servers/${encodeURIComponent(deletedId)}`, "DELETE");
  state.selectedServerId = null;
  state.detailData = null;
  switchView("overview");
  await loadOverview();
  notice("已移除服务器。");
});

bindDialogControls({
  onSubmitServer: async ({ mode, id, payload }) => {
    if (mode === "create") {
      const res = await probeApi("/probe/api/servers", "POST", payload);
      notice(`已添加服务器 ${res.id}，请完成 Agent 注册。`);
      await loadOverview();
      return { enroll: res };
    } else {
      await probeApi(`/probe/api/servers/${encodeURIComponent(id)}`, "PUT", payload);
      notice("已更新服务器信息。");
      await refreshCurrent();
      return null;
    }
  },
  onConfirmSpeedtest: async (preset) => {
    if (!state.selectedServerId) return;
    const res = await probeApi(`/probe/api/servers/${encodeURIComponent(state.selectedServerId)}/tasks`, "POST", {
      task: "speedtest",
      preset,
      confirm_traffic: true,
    });
    notice(`已发起手动带宽测速任务：${res.task_id}`);
    await loadDetailSafe();
  },
});

// React to workbench display zone updates.
window.addEventListener("personal-hub-display-zone", () => {
  if (io.session && !io.busy) void refreshCurrent();
});

// Gentle 60s background refresh while visible & idle on overview/detail (race-guarded).
setInterval(() => {
  void silentRefresh();
}, 60_000);

io.lock();
