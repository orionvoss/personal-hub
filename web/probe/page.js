import { $, bindErrors } from "/assets/shared/dom.js";
import { createAccess, bindAccessControls } from "/assets/shared/access.js";
import { createSyncApi, requestJSON } from "/assets/shared/requests.js";
import { renderOverview } from "./overview.js";
import { renderDetailView } from "./detail.js";
import { renderCompareView } from "./compare.js";
import { renderBillingView } from "./billing.js";
import { renderSettingsView } from "./settings.js";
import { bindDialogControls, openEnrollDialog, openServerDialog } from "./dialogs.js";

const status = (text, error = false) => {
  $("status").textContent = text;
  $("status").classList.toggle("error", error);
};
const notice = (text, error = false) => {
  const el = $("probe-notice");
  if (!text) {
    el.hidden = true;
    el.textContent = "";
    return;
  }
  el.textContent = text;
  el.classList.toggle("error", error);
  el.hidden = false;
};
const show = (error) => {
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

async function probeApi(path, method = "GET", body) {
  const own = io.session;
  if (!own) throw failure("unauthorized", 401);
  await access.assertAccess();
  const headers = access.headers(own.clientId);
  if (body !== undefined) headers["Content-Type"] = "application/json";
  try {
    return await requestJSON(path, { method, headers, body, signal: own.controller.signal }, failure);
  } catch (err) {
    if (err.code === "unauthorized" || err.status === 401) {
      await access.invalidateLocal("unauthorized");
      disconnect();
    }
    throw err;
  }
}

function lock() {
  const busy = io.busy || io.accessing;
  for (const id of ["connect", "logout", "reconnect"]) $(id).disabled = busy;
  for (const id of ["refresh", "reconnect-online", "probe-add-btn"]) $(id).disabled = !io.session || busy;
  $("baseline").hidden = true;
}

function disconnect() {
  io.session?.controller.abort();
  io.session = null;
  io.busy = false;
  $("login-form").hidden = false;
  $("logout").hidden = true;
  $("probe-cards").replaceChildren();
  $("detail-body").replaceChildren();
  $("view-compare").replaceChildren();
  $("view-billing").replaceChildren();
  $("view-settings").replaceChildren();
  notice("");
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
  const data = await probeApi("/probe/api/overview");
  state.overviewData = data;
  renderOverview(data, state, (serverId) => openDetail(serverId));
}

async function openDetail(serverId, keepTab = true) {
  if (state.view === "overview") {
    state.savedScrollY = window.scrollY;
  }
  state.selectedServerId = serverId;
  if (!keepTab) state.detailTab = "summary";
  switchView("detail");
  window.scrollTo({ top: 0, behavior: "instant" });
  await loadDetail();
}

async function loadDetail() {
  const id = state.selectedServerId;
  if (!id) return;
  if (!state.overviewData) {
    state.overviewData = await probeApi("/probe/api/overview");
  }
  const [detail, metricsSeries, netQuality] = await Promise.all([
    probeApi(`/probe/api/servers/${encodeURIComponent(id)}`),
    probeApi(`/probe/api/servers/${encodeURIComponent(id)}/metrics?range=${state.metricsRange}`),
    probeApi(`/probe/api/servers/${encodeURIComponent(id)}/net-quality?range=${state.netRange}`),
  ]);
  state.detailData = detail;
  renderDetailView({
    detail,
    metricsSeries,
    netQuality,
    activeTab: state.detailTab,
    metricsRange: state.metricsRange,
    netRange: state.netRange,
    allServers: state.overviewData?.servers || [],
    actions: {
      onMetricsRange: async (r) => { state.metricsRange = r; await loadDetail(); },
      onNetRange: async (r) => { state.netRange = r; await loadDetail(); },
      triggerTask: async (task, extra = {}) => {
        const res = await probeApi(`/probe/api/servers/${encodeURIComponent(id)}/tasks`, "POST", { task, ...extra });
        notice(`已提交检测任务：${res.task_id}`);
        await loadDetail();
      },
      cancelTask: async (taskId) => {
        await probeApi(`/probe/api/servers/${encodeURIComponent(id)}/tasks/${encodeURIComponent(taskId)}/cancel`, "POST", {});
        notice(`已请求取消任务：${taskId}`);
        await loadDetail();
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

async function loadCompare() {
  if (!state.overviewData) state.overviewData = await probeApi("/probe/api/overview");
  const allServers = state.overviewData.servers || [];
  let data = { servers: [] };
  if (!state.compareTouched || state.compareIds.size > 0) {
    const query = state.compareIds.size ? `?ids=${encodeURIComponent([...state.compareIds].join(","))}` : "";
    data = await probeApi("/probe/api/compare" + query);
  }
  renderCompareView($("view-compare"), data, allServers, state.compareIds, state.compareTouched, async (id, checked) => {
    if (!state.compareTouched) {
      state.compareTouched = true;
      state.compareIds = new Set(allServers.map((s) => s.id));
    }
    if (checked) state.compareIds.add(id);
    else state.compareIds.delete(id);
    await loadCompare();
  });
}

async function loadBilling() {
  const data = await probeApi("/probe/api/billing");
  renderBillingView($("view-billing"), data, async (id) => {
    const det = await probeApi(`/probe/api/servers/${encodeURIComponent(id)}`);
    openServerDialog({ ...det.server, billing: det.server.billing });
  });
}

async function loadSettings() {
  const data = await probeApi("/probe/api/settings");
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
    await loadDetail();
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
    await loadDetail();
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
  await loadDetail();
});

on("detail-delete-btn", "click", async () => {
  if (!state.selectedServerId) return;
  if (!confirm("确定移除此服务器及其所有探针历史数据？")) return;
  await probeApi(`/probe/api/servers/${encodeURIComponent(state.selectedServerId)}`, "DELETE");
  notice("已移除服务器。");
  state.selectedServerId = null;
  switchView("overview");
  await loadOverview();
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
    await loadDetail();
  },
});

// React to workbench display zone updates.
window.addEventListener("personal-hub-display-zone", () => {
  if (io.session && !io.busy) void refreshCurrent();
});

// Gentle 60s background refresh while visible & idle on overview/detail.
setInterval(() => {
  if (!document.hidden && io.session && !io.busy && !document.querySelector("dialog[open]") && (state.view === "overview" || state.view === "detail")) {
    void refreshCurrent();
  }
}, 60_000);

io.lock();
