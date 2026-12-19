import { $, bindErrors } from "/assets/shared/dom.js";
import { createAccess, bindAccessControls } from "/assets/shared/access.js";
import { createSyncApi, requestJSON } from "/assets/shared/requests.js";
import { renderOverview } from "./overview.js";
import { renderDetailError, renderDetailLoading, renderDetailView } from "./detail.js";
import { renderCompareView } from "./compare.js";
import { renderBillingView } from "./billing.js";
import { renderSettingsView } from "./settings.js";
import {
  bindDialogControls,
  clearAllDialogs,
  closeServerScopedDialogs,
  openEnrollDialog,
  openServerDialog,
  openSpeedtestDialog,
} from "./dialogs.js";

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

const failure = (code, statusCode = 0) => {
  const messages = {
    unauthorized: "请登录后查看探针面板。",
    invalid_response: statusCode >= 500
      ? `服务器暂时不可用（HTTP ${statusCode}），请重试。`
      : "服务器响应异常，请刷新重试。",
    service_unavailable: "服务暂时不可用（HTTP 503），请稍后重试。",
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
  };
  return Object.assign(
    new Error(messages[code] || (statusCode >= 500 ? `服务暂时不可用（HTTP ${statusCode}）：${code}` : "操作未完成：" + code)),
    { code, status: statusCode },
  );
};

const access = createAccess("probe");
const io = { access, session: null, pending: null, busy: false, accessing: false, preparing: false };

const state = {
  view: "overview", // overview | detail | compare | billing | settings
  statusFilter: "all",
  group: "",
  sort: "order",
  savedScrollY: 0,
  selectedServerId: null,
  detailStatus: "idle", // idle | loading | ready | error
  detailActionBusy: false,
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

function knownServerName(serverId) {
  const found = (state.overviewData?.servers || []).find((s) => s.id === serverId);
  return found?.name || serverId || "服务器";
}

function syncDetailServerSwitch(allServers, targetId) {
  const sw = $("detail-server-switch");
  const opts = allServers.map((item) => new Option(item.name + (item.online ? "" : " (未连接)"), item.id));
  if (targetId && !allServers.some((item) => item.id === targetId)) {
    opts.push(new Option(knownServerName(targetId), targetId));
  }
  sw.replaceChildren(...opts);
  sw.value = targetId || "";
}

function getReadyDetailServer() {
  if (
    !io.session
    || state.view !== "detail"
    || state.detailStatus !== "ready"
    || !state.detailData?.server
    || state.detailData.server.id !== state.selectedServerId
  ) {
    return null;
  }
  return state.detailData.server;
}

function setDetailActionButtons(server) {
  const editBtn = $("detail-edit-btn");
  const enrollBtn = $("detail-enroll-btn");
  const revokeBtn = $("detail-revoke-btn");
  const deleteBtn = $("detail-delete-btn");
  if (!server) {
    editBtn.disabled = true;
    for (const btn of [enrollBtn, revokeBtn, deleteBtn]) {
      btn.hidden = true;
      btn.disabled = true;
    }
    return;
  }
  const locked = state.detailActionBusy || io.busy || io.accessing;
  editBtn.disabled = locked;
  enrollBtn.hidden = !!server.is_local;
  enrollBtn.disabled = locked || !!server.is_local;
  revokeBtn.hidden = !!server.is_local || !!server.revoked;
  revokeBtn.disabled = locked || !!server.is_local || !!server.revoked;
  deleteBtn.hidden = !!server.is_local;
  deleteBtn.disabled = locked || !!server.is_local;
}

function resetDetailHeader(targetId = null, mode = "idle") {
  if (mode === "loading") {
    const label = knownServerName(targetId);
    $("detail-name").textContent = label;
    $("detail-subtitle").textContent = "正在加载服务器详情…";
    syncDetailServerSwitch(state.overviewData?.servers || [], targetId);
    setDetailActionButtons(null);
    renderDetailLoading($("detail-body"), label);
    return;
  }
  if (mode === "error") {
    $("detail-name").textContent = knownServerName(targetId);
    $("detail-subtitle").textContent = "加载失败";
    syncDetailServerSwitch(state.overviewData?.servers || [], targetId);
    setDetailActionButtons(null);
    return;
  }
  $("detail-name").textContent = "服务器";
  $("detail-subtitle").textContent = "";
  $("detail-server-switch").replaceChildren();
  $("detail-body").replaceChildren();
  setDetailActionButtons(null);
}

function syncDetailTabSelection() {
  for (const btn of document.querySelectorAll("[data-detail-tab]")) {
    btn.setAttribute("aria-selected", String(btn.dataset.detailTab === state.detailTab));
  }
}

function handleOpenServer(serverId) {
  void openDetail(serverId);
}

function lock() {
  const busy = io.busy || io.accessing;
  for (const id of ["connect", "logout", "reconnect"]) $(id).disabled = busy;
  for (const id of ["refresh", "reconnect-online", "probe-add-btn"]) $(id).disabled = !io.session || busy;
  setDetailActionButtons(getReadyDetailServer());
  $("baseline").hidden = true;
}

function resetState() {
  state.view = "overview";
  state.statusFilter = "all";
  state.group = "";
  state.sort = "order";
  state.savedScrollY = 0;
  state.selectedServerId = null;
  state.detailStatus = "idle";
  state.detailActionBusy = false;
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
  $("view-compare").replaceChildren();
  $("view-billing").replaceChildren();
  $("view-settings").replaceChildren();
  resetDetailHeader(null, "idle");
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
  if (nextView !== "detail") {
    detailReqSeq++;
    detailAbort?.abort();
    detailAbort = null;
    closeServerScopedDialogs();
    state.selectedServerId = null;
    state.detailData = null;
    state.detailStatus = "idle";
    state.detailActionBusy = false;
    resetDetailHeader(null, "idle");
  }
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
  renderOverview(data, state, handleOpenServer);
  if (data.health && !data.health.key_ok && $("probe-notice").hidden) {
    notice("提示：探针密钥 .probe.key 异常或与已保存密钥不匹配，请在「探针设置」检查。", true);
  }
}

async function returnToOverview() {
  notice("");
  switchView("overview");
  try {
    await loadOverview();
  } catch (err) {
    show(err);
    return;
  }
  requestAnimationFrame(() => window.scrollTo({ top: state.savedScrollY, behavior: "instant" }));
}

async function openDetail(serverId, keepTab = true) {
  if (!serverId || !io.session) return false;
  if (state.view === "overview") {
    state.savedScrollY = window.scrollY;
  }
  notice("");
  closeServerScopedDialogs();
  detailReqSeq++;
  detailAbort?.abort();
  detailAbort = null;
  state.selectedServerId = serverId;
  state.detailData = null;
  state.detailStatus = "loading";
  state.detailActionBusy = false;
  if (!keepTab) state.detailTab = "summary";
  switchView("detail");
  syncDetailTabSelection();
  resetDetailHeader(serverId, "loading");
  window.scrollTo({ top: 0, behavior: "instant" });
  return await loadDetail();
}

async function loadDetail({ silent = false } = {}) {
  const own = io.session;
  const id = state.selectedServerId;
  if (!id || !own || state.view !== "detail") return false;
  const sameServerReady = state.detailStatus === "ready" && state.detailData?.server?.id === id;
  if (!sameServerReady) {
    state.detailStatus = "loading";
    state.detailData = null;
    resetDetailHeader(id, "loading");
  }
  syncDetailTabSelection();
  const { seq, signal } = nextDetailSignal();
  const controller = detailAbort;
  const reqTab = state.detailTab;
  const reqMetricsRange = state.metricsRange;
  const reqNetRange = state.netRange;

  try {
    if (!state.overviewData) {
      const ov = await probeApi("/probe/api/overview", "GET", undefined, signal);
      if (seq !== detailReqSeq || io.session !== own || state.view !== "detail" || state.selectedServerId !== id) return false;
      state.overviewData = ov;
      if (!sameServerReady) resetDetailHeader(id, "loading");
    }
    const [detail, metricsSeries, netQuality] = await Promise.all([
      probeApi(`/probe/api/servers/${encodeURIComponent(id)}`, "GET", undefined, signal),
      probeApi(`/probe/api/servers/${encodeURIComponent(id)}/metrics?range=${reqMetricsRange}`, "GET", undefined, signal),
      probeApi(`/probe/api/servers/${encodeURIComponent(id)}/net-quality?range=${reqNetRange}`, "GET", undefined, signal),
    ]);
    if (seq !== detailReqSeq || io.session !== own || state.view !== "detail" || state.selectedServerId !== id) return false;
    if (!detail?.server || detail.server.id !== id) {
      throw failure("invalid_response");
    }

    state.detailData = detail;
    state.detailStatus = "ready";
    const boundId = detail.server.id;
    const boundName = detail.server.name;
    const boundSeq = seq;
    const isCurrentReady = () =>
      io.session === own && detailReqSeq === boundSeq && getReadyDetailServer()?.id === boundId;

    renderDetailView({
      detail,
      metricsSeries,
      netQuality,
      activeTab: state.detailTab || reqTab,
      metricsRange: reqMetricsRange,
      netRange: reqNetRange,
      allServers: state.overviewData?.servers || [],
      actions: {
        onMetricsRange: async (r) => {
          if (!isCurrentReady()) return;
          state.metricsRange = r;
          await loadDetail();
        },
        onNetRange: async (r) => {
          if (!isCurrentReady()) return;
          state.netRange = r;
          await loadDetail();
        },
        triggerTask: async (task, extra = {}) => {
          if (!isCurrentReady()) return;
          try {
            const res = await probeApi(`/probe/api/servers/${encodeURIComponent(boundId)}/tasks`, "POST", { task, ...extra });
            if (!isCurrentReady()) return;
            notice(`已提交检测任务：${res.task_id}`);
            await loadDetail();
          } catch (err) {
            if (isCurrentReady()) show(err);
          }
        },
        cancelTask: async (taskId) => {
          if (!isCurrentReady()) return;
          try {
            await probeApi(`/probe/api/servers/${encodeURIComponent(boundId)}/tasks/${encodeURIComponent(taskId)}/cancel`, "POST", {});
            if (!isCurrentReady()) return;
            notice(`已请求取消任务：${taskId}`);
            await loadDetail();
          } catch (err) {
            if (isCurrentReady()) show(err);
          }
        },
        refreshIpQuality: async () => {
          if (!isCurrentReady()) return;
          try {
            const res = await probeApi(`/probe/api/servers/${encodeURIComponent(boundId)}/ip-quality/refresh`, "POST", {});
            if (!isCurrentReady()) return;
            notice(res.started_families?.length ? `已在主服务器发起 IPv${res.started_families.join("/")} 质量查询` : "当前无可用公网 IP 或查询已在进行中");
          } catch (err) {
            if (isCurrentReady()) show(err);
          }
        },
        openSpeedtest: () => {
          if (!isCurrentReady()) return;
          openSpeedtestDialog({ id: boundId, name: boundName });
        },
      },
    });
    setDetailActionButtons(detail.server);
    return true;
  } catch (err) {
    if (err?.aborted || seq !== detailReqSeq || io.session !== own || state.view !== "detail" || state.selectedServerId !== id) {
      return false;
    }
    controller?.abort();
    if (silent && sameServerReady) {
      status(err.message, true);
      return false;
    }
    state.detailStatus = "error";
    state.detailData = null;
    resetDetailHeader(id, "error");
    renderDetailError($("detail-body"), {
      serverLabel: knownServerName(id),
      message: err.message,
      onRetry: () => { void loadDetail(); },
      onBack: () => { void returnToOverview(); },
    });
    show(err);
    return false;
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
    let ok = true;
    if (state.view === "overview") await loadOverview();
    else if (state.view === "detail") ok = await loadDetail();
    else if (state.view === "compare") await loadCompare();
    else if (state.view === "billing") await loadBilling();
    else if (state.view === "settings") await loadSettings();
    if (ok !== false) status("探针数据已更新。");
  } catch (err) {
    show(err);
  } finally {
    io.busy = false;
    io.lock();
  }
}

async function silentRefresh() {
  if (document.hidden || !io.session || io.busy || state.detailActionBusy || document.querySelector("dialog[open]")) return;
  try {
    if (state.view === "overview") await loadOverview();
    else if (state.view === "detail" && state.detailStatus === "ready") await loadDetail({ silent: true });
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
    if (state.overviewData) renderOverview(state.overviewData, state, handleOpenServer);
  });
}

on("probe-group-filter", "change", () => {
  state.group = $("probe-group-filter").value;
  if (state.overviewData) renderOverview(state.overviewData, state, handleOpenServer);
});

on("probe-sort", "change", () => {
  state.sort = $("probe-sort").value;
  if (state.overviewData) renderOverview(state.overviewData, state, handleOpenServer);
});

on("probe-add-btn", "click", () => openServerDialog(null));
on("refresh", "click", refreshCurrent);
on("reconnect-online", "click", () => io.reconnectOnline());

on("detail-back", "click", returnToOverview);

on("detail-server-switch", "change", () => {
  const nextId = $("detail-server-switch").value;
  if (nextId && nextId !== state.selectedServerId) void openDetail(nextId, true);
});

const detailTabButtons = [...document.querySelectorAll("[data-detail-tab]")];
for (const btn of detailTabButtons) {
  btn.addEventListener("click", () => {
    state.detailTab = btn.dataset.detailTab;
    syncDetailTabSelection();
    if (state.detailStatus === "ready") void loadDetail();
  });
  btn.addEventListener("keydown", (event) => {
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
    syncDetailTabSelection();
    if (state.detailStatus === "ready") void loadDetail();
  });
}

on("detail-edit-btn", "click", () => {
  const srv = getReadyDetailServer();
  if (!srv || state.detailActionBusy) return;
  openServerDialog(structuredClone(srv));
});

on("detail-enroll-btn", "click", async () => {
  const own = io.session;
  const srv = getReadyDetailServer();
  if (!srv || srv.is_local || state.detailActionBusy) return;
  const targetId = srv.id;
  state.detailActionBusy = true;
  setDetailActionButtons(srv);
  try {
    const res = await probeApi(`/probe/api/servers/${encodeURIComponent(targetId)}/enrollment`, "POST", {});
    if (io.session !== own || getReadyDetailServer()?.id !== targetId) return;
    openEnrollDialog(res);
  } finally {
    if (io.session === own) {
      state.detailActionBusy = false;
      setDetailActionButtons(getReadyDetailServer());
    }
  }
});

on("detail-revoke-btn", "click", async () => {
  const own = io.session;
  const srv = getReadyDetailServer();
  if (!srv || srv.is_local || srv.revoked || state.detailActionBusy) return;
  const targetId = srv.id;
  const targetName = srv.name;
  if (!confirm(`确定撤销服务器「${targetName}」（${targetId}）的 Agent 凭据？撤销后将立即拒绝其上报。`)) return;
  if (io.session !== own || getReadyDetailServer()?.id !== targetId || state.detailActionBusy) return;
  state.detailActionBusy = true;
  setDetailActionButtons(srv);
  try {
    await probeApi(`/probe/api/servers/${encodeURIComponent(targetId)}/revoke`, "POST", {});
    if (io.session !== own || getReadyDetailServer()?.id !== targetId) return;
    notice(`已撤销服务器「${targetName}」的 Agent 凭据。`);
    await loadDetail();
  } finally {
    if (io.session === own) {
      state.detailActionBusy = false;
      setDetailActionButtons(getReadyDetailServer());
    }
  }
});

on("detail-delete-btn", "click", async () => {
  const own = io.session;
  const srv = getReadyDetailServer();
  if (!srv || srv.is_local || state.detailActionBusy) return;
  const targetId = srv.id;
  const targetName = srv.name;
  if (!confirm(`确定移除服务器「${targetName}」（${targetId}）及其所有探针历史数据？`)) return;
  if (io.session !== own || getReadyDetailServer()?.id !== targetId || state.detailActionBusy) return;
  state.detailActionBusy = true;
  setDetailActionButtons(srv);
  try {
    await probeApi(`/probe/api/servers/${encodeURIComponent(targetId)}`, "DELETE");
    if (io.session !== own) return;
    switchView("overview");
    await loadOverview();
    notice(`已移除服务器「${targetName}」。`);
  } finally {
    if (io.session === own) {
      state.detailActionBusy = false;
      setDetailActionButtons(getReadyDetailServer());
    }
  }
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
  onConfirmSpeedtest: async (preset, serverId) => {
    const srv = getReadyDetailServer();
    if (!srv || !serverId || srv.id !== serverId) {
      throw failure("server_not_found");
    }
    const targetId = srv.id;
    const res = await probeApi(`/probe/api/servers/${encodeURIComponent(targetId)}/tasks`, "POST", {
      task: "speedtest",
      preset,
      confirm_traffic: true,
    });
    if (getReadyDetailServer()?.id === targetId) {
      notice(`已发起「${srv.name}」手动带宽测速任务：${res.task_id}`);
      await loadDetail();
    }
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
