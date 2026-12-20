import { $, node, bindErrors } from "/assets/shared/dom.js";
import { createAccess, bindAccessControls } from "/assets/shared/access.js";
import { createSyncApi, requestJSON } from "/assets/shared/requests.js";
import { renderOverview } from "./overview.js";
import {
  renderDetailError,
  renderDetailLoading,
  renderDetailView,
  renderPending,
  setServiceBusy,
  updateActiveTasksSection,
  updateDetailSubtitle,
  updateDiskMounts,
  updateIpSection,
  updateNetQualitySection,
  updateServiceRows,
  updateSpeedtestSection,
  updateSummaryChart,
  updateSummaryStats,
} from "./detail.js";
import { renderCompareView } from "./compare.js";
import { renderSettingsView } from "./settings.js";
import { formatTaskLabel, taskStateLabel } from "./format.js";
import {
  bindDialogControls,
  clearAllDialogs,
  closeServerScopedDialogs,
  openEnrollDialog,
  openServerDialog,
  openSpeedtestDialog,
} from "./dialogs.js";

let statusSource = "";
const status = (text, error = false, source = "") => {
  statusSource = source;
  $("status").textContent = text;
  $("status").classList.toggle("error", error);
};

let noticeTimer = null;
const notice = (text, options = {}) => {
  const opts = typeof options === "boolean" ? { tone: options ? "error" : "info" } : options;
  const tone = opts.tone || "info";
  const persist = opts.persist || tone === "working" || tone === "error";
  if (noticeTimer) {
    clearTimeout(noticeTimer);
    noticeTimer = null;
  }
  const el = $("probe-notice");
  if (!text) {
    el.hidden = true;
    el.replaceChildren();
    el.className = "probe-notice";
    return;
  }
  el.className = "probe-notice"
    + (tone === "error" ? " error" : "")
    + (tone === "working" ? " is-working" : "")
    + (tone === "ok" ? " is-ok" : "");
  const parts = [node("span", text, "probe-notice-text")];
  if (opts.cancelAction) {
    const cancelBtn = node("button", "取消", "probe-notice-btn danger");
    cancelBtn.type = "button";
    cancelBtn.onclick = opts.cancelAction;
    parts.push(cancelBtn);
  }
  if (tone === "error" || opts.dismissible) {
    const closeBtn = node("button", "关闭", "probe-notice-btn");
    closeBtn.type = "button";
    closeBtn.onclick = () => notice("");
    parts.push(closeBtn);
  }
  el.replaceChildren(...parts);
  el.hidden = false;
  if (!persist) {
    const delay = tone === "ok" ? 4000 : 5000;
    noticeTimer = setTimeout(() => {
      noticeTimer = null;
      if (el.querySelector(".probe-notice-text")?.textContent === text) notice("");
    }, delay);
  }
};

const show = (error) => {
  if (error?.aborted) return;
  status(error.message, true);
  notice(error.message, { tone: "error" });
};
const on = bindErrors(show);

const failure = (code, statusCode = 0) => {
  const messages = {
    unauthorized: "请先登录。",
    invalid_response: statusCode >= 500
      ? `服务暂不可用（HTTP ${statusCode}）。`
      : "响应异常，请重试。",
    service_unavailable: "服务暂不可用（HTTP 503）。",
    network: "网络连接失败。",
    notes_too_long: "备注最多 1502 个字符。",
    already_registered: "设备已接入，重绑前请先撤销旧凭据。",
    server_not_found: "未找到该服务器。",
    server_already_exists: "该服务器 ID 已存在。",
    invalid_price: "价格格式无效（最多 4 位小数）。",
    invalid_date: "日期格式应为 YYYY-MM-DD。",
    invalid_currency: "币种应为 3 位字母代码。",
    invalid_collection_interval: "采集间隔超出允许范围。",
    speedtest_confirmation_required: "请先确认带宽测速。",
    speedtest_already_running: "已有测速正在进行。",
    probe_db_unavailable: "探针库不可用（其余模块正常运行），请检查日志或恢复备份。",
    probe_key_unavailable: ".probe.key 不可用，暂无法保存或解密 API Key。",
  };
  return Object.assign(
    new Error(messages[code] || (statusCode >= 500 ? `服务暂不可用（HTTP ${statusCode}）` : "操作失败：" + code)),
    { code, status: statusCode },
  );
};

const access = createAccess("probe");
const io = { access, session: null, pending: null, busy: false, accessing: false, preparing: false };

const state = {
  view: "overview", // overview | detail | compare | settings
  statusFilter: "all",
  sort: "order",
  savedScrollY: 0,
  detailTarget: null, // A new object on every visit, including A → B → A.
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
let seriesReqSeq = 0;
let seriesAbort = null;
let refreshSeq = 0;
let tracking = null;
const savedBtnLabels = new WeakMap();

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

function nextSeriesSignal() {
  seriesAbort?.abort();
  seriesAbort = new AbortController();
  return { seq: ++seriesReqSeq, signal: seriesAbort.signal };
}

function invalidateDetailRequest() {
  detailReqSeq++;
  detailAbort?.abort();
  detailAbort = null;
  seriesReqSeq++;
  seriesAbort?.abort();
  seriesAbort = null;
}

function setButtonsBusy(busy, activeLabel = "") {
  const buttons = document.querySelectorAll("[data-probe-action]");
  for (const btn of buttons) {
    if (busy) {
      if (!savedBtnLabels.has(btn)) savedBtnLabels.set(btn, btn.textContent);
      btn.disabled = true;
      if (activeLabel && btn.dataset.probeAction === activeLabel) {
        btn.classList.add("is-busy");
      }
    } else {
      btn.disabled = false;
      btn.classList.remove("is-busy");
      if (savedBtnLabels.has(btn)) {
        btn.textContent = savedBtnLabels.get(btn);
        savedBtnLabels.delete(btn);
      }
    }
  }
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

function syncOverviewServer(id, fields) {
  const overview = state.overviewData;
  const card = overview?.servers.find((s) => s.id === id);
  if (!card) return;
  const wasOnline = card.online;
  for (const key of ["name", "region_code", "region_label", "sort_order",
    "online", "registered", "revoked", "agent_version", "last_seen_at"]) {
    if (key in fields) card[key] = fields[key];
  }
  if (wasOnline !== card.online) {
    overview.counts.online += card.online ? 1 : -1;
    overview.counts.offline += card.online ? -1 : 1;
  }
}

function syncDetailServerSwitch(targetId) {
  const allServers = state.overviewData?.servers || [];
  const sw = $("detail-server-switch");
  const opts = allServers.map((item) => {
    const suffix = item.revoked ? "已撤销" : item.online ? "" : item.registered || item.is_local ? "离线" : "待接入";
    return new Option(item.name + (suffix ? ` (${suffix})` : ""), item.id);
  });
  if (targetId && !allServers.some((item) => item.id === targetId)) {
    opts.push(new Option(getReadyDetailServer()?.name || knownServerName(targetId), targetId));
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
    || state.detailData.server.id !== state.detailTarget?.id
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
  enrollBtn.disabled = locked || !!server.is_local || !!server.registered;
  enrollBtn.title = server.registered ? "已接入，重绑需先撤销旧凭据" : "";
  revokeBtn.hidden = !!server.is_local || !!server.revoked;
  revokeBtn.disabled = locked || !!server.is_local || !!server.revoked;
  deleteBtn.hidden = !!server.is_local;
  deleteBtn.disabled = locked || !!server.is_local;
}

function resetDetailHeader(targetId = null, mode = "idle") {
  if (mode === "loading") {
    const label = knownServerName(targetId);
    $("detail-name").textContent = label;
    $("detail-subtitle").textContent = "加载中…";
    syncDetailServerSwitch(targetId);
    setDetailActionButtons(null);
    renderDetailLoading($("detail-body"), label);
    return;
  }
  if (mode === "error") {
    $("detail-name").textContent = knownServerName(targetId);
    $("detail-subtitle").textContent = "加载失败";
    syncDetailServerSwitch(targetId);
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
  state.sort = "order";
  state.savedScrollY = 0;
  state.detailTarget = null;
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
  stopTracking({ clearNotice: true });
  viewReqSeq++;
  viewAbort?.abort();
  viewAbort = null;
  invalidateDetailRequest();
  clearAllDialogs();
  resetState();
  $("probe-cards").replaceChildren();
  $("view-compare").replaceChildren();
  $("view-settings").replaceChildren();
  resetDetailHeader(null, "idle");
  $("probe-sort").value = "order";
  $("probe-overview-note").textContent = "";
  $("count-total").textContent = "0";
  $("count-online").textContent = "0";
  $("count-offline").textContent = "0";
  $("probe-empty").hidden = true;
  $("probe-history-key").hidden = true;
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
  stopTracking({ clearNotice: true });
  if (statusSource === "detail") status("已连接探针。");
  if (nextView !== "detail") {
    invalidateDetailRequest();
    closeServerScopedDialogs();
    state.detailTarget = null;
    state.detailData = null;
    state.detailStatus = "idle";
    state.detailActionBusy = false;
    resetDetailHeader(null, "idle");
  }
  state.view = nextView;
  for (const name of ["overview", "detail", "compare", "settings"]) {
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
    notice(".probe.key 异常，请在「设置」检查。", { tone: "error" });
  }
}

async function returnToOverview() {
  notice("");
  switchView("overview");
  if (state.overviewData) {
    renderOverview(state.overviewData, state, handleOpenServer);
    requestAnimationFrame(() => window.scrollTo({ top: state.savedScrollY, behavior: "instant" }));
  }
  try {
    await loadOverview();
  } catch (err) {
    show(err);
    return;
  }
  if (!state.overviewData) return;
  requestAnimationFrame(() => window.scrollTo({ top: state.savedScrollY, behavior: "instant" }));
}

async function openDetail(serverId, keepTab = true) {
  if (!serverId || !io.session) return false;
  if (state.view === "overview") state.savedScrollY = window.scrollY;
  notice("");
  closeServerScopedDialogs();
  viewReqSeq++;
  viewAbort?.abort();
  invalidateDetailRequest();
  state.detailTarget = { id: serverId };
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

function makeDetailActions(page, isCurrentVisit, isCurrentReady, isRendered) {
  return {
    onMetricsRange: (r) => {
      if (!isRendered() || state.metricsRange === r) return;
      state.metricsRange = r;
      void fetchMetricsSeries(page, r, isCurrentReady);
    },
    onNetRange: (r) => {
      if (!isRendered() || state.netRange === r) return;
      state.netRange = r;
      void fetchNetQuality(page, r, isCurrentReady);
    },
    triggerTask: (task, extra = {}) => {
      if (isRendered()) void submitMeasurement(task, extra).catch(show);
    },
    cancelTask: async (taskId) => {
      if (!isCurrentReady()) return;
      try {
        await probeApi(page.base + "/tasks/" + encodeURIComponent(taskId) + "/cancel", "POST", {});
        if (!isCurrentReady()) return;
        if (tracking?.id === taskId) stopTracking({ clearNotice: false });
        removeActiveTask(taskId);
        notice("任务已取消。", { tone: "ok" });
      } catch (err) {
        if (isCurrentReady()) show(err);
      }
    },
    refreshIpQuality: () => {
      if (isRendered()) void submitMeasurement("ip_quality").catch(show);
    },
    openSpeedtest: () => {
      if (isRendered()) openSpeedtestDialog(page.server);
    },
  };
}

async function fetchMetricsSeries(page, range, isCurrentReady, { flash = false } = {}) {
  const { seq, signal } = nextSeriesSignal();
  if (state.detailTab === "summary") {
    updateSummaryChart(
      page.metricsSeries?.range === range ? page.metricsSeries : null,
      range,
      true,
      page.actions.onMetricsRange,
    );
  }
  try {
    const series = await probeApi(page.base + "/metrics?range=" + range, "GET", undefined, signal);
    if (seq !== seriesReqSeq || !isCurrentReady() || state.detailData !== page) return;
    if (series.server_id !== page.server.id) throw failure("invalid_response");
    page.metricsSeries = series;
    if (state.detailTab === "summary" && state.metricsRange === range) {
      updateSummaryChart(series, range, false, page.actions.onMetricsRange);
      if (flash) {
        const panel = document.getElementById("probe-summary-chart-panel");
        if (panel) {
          panel.classList.remove("probe-updated");
          void panel.offsetWidth;
          panel.classList.add("probe-updated");
        }
      }
    }
  } catch (err) {
    if (err?.aborted || seq !== seriesReqSeq) return;
    if (state.detailTab === "summary" && state.detailData === page) {
      updateSummaryChart(page.metricsSeries, range, false, page.actions.onMetricsRange);
    }
    notice("趋势图加载失败：" + err.message, { tone: "error" });
  }
}

async function fetchNetQuality(page, range, isCurrentReady, { flash = false } = {}) {
  const { seq, signal } = nextSeriesSignal();
  if (state.detailTab === "network") {
    updateNetQualitySection(
      page.netQuality?.range === range ? page.netQuality : null,
      range,
      true,
      page.actions.onNetRange,
      false,
    );
  }
  try {
    const net = await probeApi(page.base + "/net-quality?range=" + range, "GET", undefined, signal);
    if (seq !== seriesReqSeq || !isCurrentReady() || state.detailData !== page) return;
    if (net.server_id !== page.server.id) throw failure("invalid_response");
    page.netQuality = net;
    if (state.detailTab === "network" && state.netRange === range) {
      updateNetQualitySection(net, range, false, page.actions.onNetRange, flash);
    }
  } catch (err) {
    if (err?.aborted || seq !== seriesReqSeq) return;
    if (state.detailTab === "network" && state.detailData === page) {
      updateNetQualitySection(page.netQuality, range, false, page.actions.onNetRange, false);
    }
    notice("三网数据加载失败：" + err.message, { tone: "error" });
  }
}

async function loadDetail({ profileOnly = false, reuse = false } = {}) {
  const own = io.session;
  const target = state.detailTarget;
  if (!target || !own || state.view !== "detail") return false;
  const { id } = target;
  const cached = state.detailData?.server?.id === id ? state.detailData : null;
  if (!cached) {
    state.detailStatus = "loading";
    state.detailData = null;
    resetDetailHeader(id, "loading");
  }
  syncDetailTabSelection();
  const { seq, signal } = nextDetailSignal();
  const controller = detailAbort;
  const isCurrentVisit = () => io.session === own && state.view === "detail" && state.detailTarget === target;
  const isCurrentRequest = () => isCurrentVisit() && seq === detailReqSeq;
  const reqMetricsRange = state.metricsRange;
  const reqNetRange = state.netRange;
  const tab = state.detailTab;
  const base = "/probe/api/servers/" + encodeURIComponent(id);

  // Fire overview lazily only if missing, never blocking detail load.
  if (!state.overviewData) {
    void probeApi("/probe/api/overview", "GET", undefined, own.controller.signal)
      .then((ov) => {
        if (io.session !== own) return;
        state.overviewData = ov;
        if (state.view === "detail" && state.detailTarget === target) syncDetailServerSwitch(id);
      })
      .catch(() => {});
  }

  // Decide whether series needs a fresh fetch; keep previously loaded caches across tab switches.
  const reuseMetrics = (reuse || profileOnly) && cached?.metricsSeries?.range === reqMetricsRange;
  const reuseNet = (reuse || profileOnly) && cached?.netQuality?.range === reqNetRange;
  const needMetrics = tab === "summary" && !reuseMetrics;
  const needNet = tab === "network" && !reuseNet;

  try {
    // Launch detail + active tab series in parallel, but render detail immediately once ready!
    const detailPromise = reuse && cached
      ? Promise.resolve(cached.detail)
      : probeApi(base, "GET", undefined, signal);
    const metricsPromise = needMetrics
      ? probeApi(base + "/metrics?range=" + reqMetricsRange, "GET", undefined, signal).catch((err) => ({ __err: err }))
      : Promise.resolve(null);
    const netPromise = needNet
      ? probeApi(base + "/net-quality?range=" + reqNetRange, "GET", undefined, signal).catch((err) => ({ __err: err }))
      : Promise.resolve(null);

    const detail = await detailPromise;
    if (!isCurrentRequest()) return false;
    if (detail.server?.id !== id) throw failure("invalid_response");

    const page = {
      server: detail.server,
      detail,
      metricsSeries: cached?.metricsSeries || null,
      netQuality: cached?.netQuality || null,
      base,
    };
    state.detailData = page;
    state.detailStatus = "ready";
    syncOverviewServer(id, detail.server);
    syncDetailServerSwitch(id);

    const isCurrentReady = () => isCurrentVisit() && getReadyDetailServer()?.id === id;
    const isRendered = () => state.detailTab === tab && state.detailData === page && isCurrentReady();
    page.actions = makeDetailActions(page, isCurrentVisit, isCurrentReady, isRendered);

    renderDetailView({
      ...page,
      metricsLoading: needMetrics && page.metricsSeries?.range !== reqMetricsRange,
      netLoading: needNet && page.netQuality?.range !== reqNetRange,
      activeTab: tab,
      metricsRange: reqMetricsRange,
      netRange: reqNetRange,
    });
    setDetailActionButtons(detail.server);
    if (statusSource === "detail") status("数据已更新。");

    if (needMetrics) {
      void metricsPromise.then((res) => {
        if (!res || !isCurrentReady() || state.detailData !== page) return;
        if (res.__err) {
          if (!res.__err.aborted && state.detailTab === "summary") {
            updateSummaryChart(page.metricsSeries, reqMetricsRange, false, page.actions.onMetricsRange);
          }
          return;
        }
        if (res.server_id !== id) return;
        page.metricsSeries = res;
        if (state.detailTab === "summary" && state.metricsRange === reqMetricsRange) {
          updateSummaryChart(res, reqMetricsRange, false, page.actions.onMetricsRange);
        }
      });
    }
    if (needNet) {
      void netPromise.then((res) => {
        if (!res || !isCurrentReady() || state.detailData !== page) return;
        if (res.__err) {
          if (!res.__err.aborted && state.detailTab === "network") {
            updateNetQualitySection(page.netQuality, reqNetRange, false, page.actions.onNetRange, false);
          }
          return;
        }
        if (res.server_id !== id) return;
        page.netQuality = res;
        if (state.detailTab === "network" && state.netRange === reqNetRange) {
          updateNetQualitySection(res, reqNetRange, false, page.actions.onNetRange, false);
        }
      });
    }
    return true;
  } catch (err) {
    if (err?.aborted || !isCurrentRequest()) return false;
    controller?.abort();
    stopTracking({ clearNotice: true });
    state.detailStatus = "error";
    state.detailData = null;
    closeServerScopedDialogs();
    resetDetailHeader(id, "error");
    renderDetailError($("detail-body"), {
      serverLabel: knownServerName(id),
      onRetry: () => { void loadDetail(); },
      onBack: () => { void returnToOverview(); },
    });
    status(err.message, true, "detail");
    return false;
  } finally {
    if (detailAbort === controller) detailAbort = null;
  }
}

function drawDetail() {
  if (!state.detailData) return;
  renderDetailView({
    ...state.detailData,
    activeTab: state.detailTab,
    metricsRange: state.metricsRange,
    netRange: state.netRange,
  });
}

function stopTracking({ clearNotice = false } = {}) {
  if (!tracking) return;
  const active = tracking;
  tracking = null;
  clearTimeout(active.deadline);
  active.controller.abort();
  setButtonsBusy(false);
  if (active.serviceBusy !== undefined) setServiceBusy(active.serviceBusy, false);
  if (clearNotice) notice("");
}

function removeActiveTask(id) {
  const page = state.detailData;
  if (!page) return;
  page.detail.tasks = (page.detail.tasks || []).filter((t) => t.task_id !== id);
  if (state.detailTab === "network") updateActiveTasksSection(page.detail, page.actions.cancelTask);
  else renderPending(page.detail);
}

function syncActiveTaskState(taskId, newState) {
  const page = state.detailData;
  if (!page) return;
  const row = (page.detail.tasks || []).find((t) => t.task_id === taskId);
  if (row) row.state = newState;
  if (state.detailTab === "network") updateActiveTasksSection(page.detail, page.actions.cancelTask);
  else renderPending(page.detail);
}

// Each manual measurement owns its POST, event-driven long-poll reads and deadline.
// Working notices NEVER auto-dismiss until the task completes, fails, or is cancelled.
async function submitMeasurement(task, extra = {}) {
  if (tracking) {
    notice("已有检测正在进行，请稍候。", { tone: "info" });
    return;
  }
  const page = state.detailData;
  if (!page) return;
  const quality = task === "ip_quality";
  const path = page.base + (quality ? "/ip-quality" : "/tasks");
  const label = formatTaskLabel(task, extra);
  const { service_label: _serviceLabel, ...postExtra } = extra;
  const job = { controller: new AbortController(), id: null, serviceBusy: task === "service_check" ? (extra.service_id || null) : undefined };
  tracking = job;
  const signal = job.controller.signal;
  const actionKey = task === "service_check" ? (extra.service_id ? "service_item" : "service_all") : task;
  setButtonsBusy(true, actionKey);
  if (job.serviceBusy !== undefined) setServiceBusy(job.serviceBusy, true);

  const cancelCurrent = () => {
    if (tracking !== job || !job.id) return;
    void page.actions.cancelTask(job.id);
  };

  job.deadline = setTimeout(() => {
    if (tracking !== job) return;
    stopTracking({ clearNotice: false });
    notice(`${label}等待超时，已保留原值。`, { tone: "error" });
  }, 180_000);

  notice(`正在提交${label}…`, { tone: "working", persist: true });

  let accepted;
  try {
    accepted = await probeApi(path + (quality ? "/refresh" : ""), "POST", quality ? {} : { task, ...postExtra }, signal);
    if (tracking !== job) return;

    if (quality) {
      const targetFamilies = [...new Set([
        ...(accepted.started_families || []),
        ...(accepted.inflight_families || []),
      ])];
      if (!targetFamilies.length) {
        stopTracking({ clearNotice: false });
        notice("暂无可查询的公网 IP。", { tone: "info" });
        return;
      }
      notice("正在查询 IP 质量…", { tone: "working", persist: true });
      await trackIpQuality(job, page, accepted, targetFamilies, signal);
      return;
    }

    if (accepted.server_id !== page.server.id || !accepted.task_id) throw failure("invalid_response");
    job.id = accepted.task_id;

    // Fast path: local CollectMetrics completed synchronously inside POST!
    if (accepted.state === "completed") {
      invalidateDetailRequest();
      await applyResult(task, accepted.result, job, page, signal, extra);
      if (tracking !== job) return;
      stopTracking({ clearNotice: false });
      notice(`${label}已更新。`, { tone: "ok" });
      return;
    }

    page.detail.tasks = [{ task_id: job.id, state: accepted.state, task: { type: task, ...postExtra } }, ...(page.detail.tasks || [])];
    if (state.detailTab === "network") updateActiveTasksSection(page.detail, page.actions.cancelTask);
    else renderPending(page.detail);

    const stateMsg = accepted.state === "running"
      ? `${label}执行中…`
      : `${label}已提交，等待节点接收…`;
    notice(stateMsg, { tone: "working", persist: true, cancelAction: cancelCurrent });
    await trackTask(job, page, task, accepted.state, label, extra, cancelCurrent, signal);
  } catch (err) {
    if (tracking !== job) return;
    stopTracking({ clearNotice: false });
    if (err?.aborted) return;
    notice(err.message || `${label}失败。`, { tone: "error" });
  }
}

async function trackIpQuality(job, page, accepted, targetFamilies, signal) {
  const familyParam = targetFamilies.join(",");
  while (tracking === job) {
    const url = `${page.base}/ip-quality?wait=15&after=${encodeURIComponent(accepted.after || 0)}&families=${encodeURIComponent(familyParam)}`;
    const data = await probeApi(url, "GET", undefined, signal);
    if (tracking !== job) return;
    const current = state.detailData;
    if (current !== page) {
      stopTracking({ clearNotice: true });
      return;
    }
    if (targetFamilies.some((v) => current.server["ipv" + v] !== accepted.addresses?.[v])) {
      throw new Error("公网 IP 已变化，请刷新。");
    }
    const freshRows = (data.current || []).filter((r) => targetFamilies.includes(r.ip_version)
      && r.ip === accepted.addresses?.[r.ip_version] && r.snapshot_id > (accepted.after || 0));
    const inflight = data.inflight_families || [];
    const settled = targetFamilies.every((v) => !inflight.includes(v) || freshRows.some((r) => r.ip_version === v));
    if (!settled) continue;

    if (freshRows.length) {
      const q = current.detail.ip_quality;
      const updatedVersions = new Set(freshRows.map((r) => r.ip_version));
      q.current = q.current.filter((r) => !updatedVersions.has(r.ip_version)).concat(freshRows);
      if (state.detailTab === "ip") updateIpSection(current.detail, true);
    }
    stopTracking({ clearNotice: false });
    notice(freshRows.length ? "IP 质量已更新。" : "IP 质量查询结束，暂未获取新快照。", { tone: freshRows.length ? "ok" : "info" });
    return;
  }
}

async function trackTask(job, page, task, initialState, label, extra, cancelCurrent, signal) {
  let lastState = initialState;
  while (tracking === job) {
    const url = `${page.base}/tasks/${encodeURIComponent(job.id)}?wait=15&since_state=${encodeURIComponent(lastState)}`;
    const data = await probeApi(url, "GET", undefined, signal);
    if (tracking !== job) return;
    if (data.server_id !== page.server.id || data.task_id !== job.id) throw failure("invalid_response");

    if (["pending", "dispatched", "running"].includes(data.state)) {
      if (data.state !== lastState) {
        lastState = data.state;
        syncActiveTaskState(job.id, data.state);
        notice(`${label}${taskStateLabel(data.state)}…`, { tone: "working", persist: true, cancelAction: cancelCurrent });
      }
      continue;
    }
    if (data.state !== "completed") {
      removeActiveTask(job.id);
      throw new Error(data.state === "cancelled" ? "任务已取消。" : data.message || `${label}失败，已保留原值。`);
    }
    invalidateDetailRequest();
    await applyResult(task, data.result, job, page, signal, extra);
    if (tracking !== job) return;
    removeActiveTask(job.id);
    stopTracking({ clearNotice: false });
    notice(`${label}已完成。`, { tone: "ok" });
    return;
  }
}

async function applyResult(task, result, job, page, signal, extra) {
  const { detail, server } = page;
  if (task === "service_check") {
    const checks = result?.service_checks?.filter((c) => (!extra.service_id || extra.service_id === c.service_id)
      && (!extra.ip_version || extra.ip_version === c.ip_version));
    if (!checks?.length) throw new Error("未收到服务结果，已保留原值。");
    detail.service_checks = detail.service_checks.filter((old) =>
      !checks.some((c) => c.service_id === old.service_id && c.ip_version === old.ip_version)).concat(checks);
    updateServiceRows(checks);
    return;
  }
  if (task === "public_ip") {
    const obs = result.public_ips;
    for (const v of [4, 6]) {
      const key = "ipv" + v;
      if (obs[key] && obs[key] !== server[key]) {
        detail.ip_quality.current = detail.ip_quality.current.filter((r) => r.ip_version !== v);
        detail.service_checks = detail.service_checks.filter((r) => r.ip_version !== v);
        server[key] = obs[key];
      }
      server[key + "_error"] = obs[key + "_error"];
    }
    server.local_ipv6 = obs.local_ipv6;
    server.ipv6_source = obs.ipv6_source;
    if (result.last_seen_at) {
      server.last_seen_at = result.last_seen_at;
      detail.server_time = Math.max(detail.server_time || 0, result.last_seen_at);
      syncOverviewServer(server.id, { last_seen_at: result.last_seen_at, online: true });
      updateDetailSubtitle(detail);
    }
    if (state.detailTab === "ip") updateIpSection(detail, true);
    else drawDetail();
    return;
  }
  if (task === "speedtest") {
    const run = result.speedtest;
    if (run.task_id !== job.id) throw failure("invalid_response");
    detail.speedtests = [{ ...run, created_at: result.created_at },
      ...detail.speedtests.filter((s) => s.task_id !== run.task_id)];
    if (state.detailTab === "network") updateSpeedtestSection(detail, true);
    return;
  }
  if (task === "collect_metrics") {
    if (result?.latest_metrics) detail.latest_metrics = result.latest_metrics;
    if (result?.latest_disk) detail.latest_disk = result.latest_disk;
    if (result?.latest_rates) detail.latest_rates = result.latest_rates;
    if (result?.last_seen_at) {
      server.last_seen_at = result.last_seen_at;
      detail.server_time = Math.max(detail.server_time || 0, result.last_seen_at);
      syncOverviewServer(server.id, { last_seen_at: result.last_seen_at, online: true });
    }
    updateDetailSubtitle(detail);
    if (state.detailTab === "summary") {
      updateSummaryStats(detail, true);
      updateDiskMounts(detail);
      // Refresh chart asynchronously without blocking immediate stats display.
      const isCurrentReady = () => io.session && state.view === "detail" && state.detailData === page;
      void fetchMetricsSeries(page, state.metricsRange, isCurrentReady, { flash: true });
    }
    return;
  }
  if (task === "net_quality") {
    const range = state.netRange;
    const series = await probeApi(page.base + "/net-quality?range=" + range, "GET", undefined, signal);
    if (signal.aborted) return;
    if (series.server_id !== server.id) throw failure("invalid_response");
    if (state.detailData !== page) throw new Error("视图已变化，请刷新查看结果。");
    page.netQuality = series;
    if (state.detailTab === "network") {
      updateNetQualitySection(series, range, false, page.actions.onNetRange, true);
    }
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

async function loadSettings() {
  const own = io.session;
  const { seq, signal } = nextViewSignal();
  const data = await probeApi("/probe/api/settings", "GET", undefined, signal);
  if (seq !== viewReqSeq || io.session !== own || state.view !== "settings") return;
  renderSettingsView($("view-settings"), data, {
    onSaveConfig: async (cfg) => {
      const res = await probeApi("/probe/api/settings", "PUT", cfg);
      notice(`已保存设置（v${res.config_version}）。`, { tone: "ok" });
      await loadSettings();
    },
    onSaveApiKey: async (provider, apiKey) => {
      const res = await probeApi("/probe/api/api-keys", "PUT", { provider, api_key: apiKey });
      notice(`已保存 ${provider} Key (${res.hint})。`, { tone: "ok" });
      await loadSettings();
    },
    onDeleteApiKey: async (provider) => {
      await probeApi(`/probe/api/api-keys/${encodeURIComponent(provider)}`, "DELETE");
      notice(`已清除 ${provider} Key。`, { tone: "ok" });
      await loadSettings();
    },
    onPrune: async (days) => {
      const res = await probeApi("/probe/api/maintenance/prune", "POST", { older_than_days: days });
      notice(`已清理 ${res.deleted_rows} 条记录。`, { tone: "ok" });
      await loadSettings();
    },
  });
}

async function refreshCurrent() {
  if (!io.session) return;
  const seq = ++refreshSeq;
  io.busy = true;
  io.lock();
  try {
    if (state.view === "overview") await loadOverview();
    else if (state.view === "detail") return await loadDetail();
    else if (state.view === "compare") await loadCompare();
    else if (state.view === "settings") await loadSettings();
    if (seq === refreshSeq) status("数据已更新。");
  } catch (err) {
    if (seq === refreshSeq) show(err);
  } finally {
    if (seq === refreshSeq) {
      io.busy = false;
      io.lock();
    }
  }
}

async function activate(saved) {
  // Probe uses its own probe.sqlite3 and does NOT run 5-module sync baseline pulls.
  const own = {
    clientId: saved.client.id,
    generation: saved.generation || saved.checkedDevice?.sync_generation || null,
    controller: new AbortController(),
    offline: false,
    baseline: false,
    syncing: false,
  };
  io.session = own;
  if (!own.generation) {
    // Non-blocking background discovery so first overview render is never delayed.
    void io.api("/devices/me", "GET", undefined, own, true)
      .then((info) => {
        if (own === io.session && typeof info?.sync_generation === "string") {
          own.generation = info.sync_generation;
        }
      })
      .catch(() => {});
  }
  if (own !== io.session) return;
  $("login-form").hidden = true;
  $("logout").hidden = false;
  status("已连接探针。");
  lock();
  await refreshCurrent();
}

Object.assign(io, {
  lock,
  disconnect,
  beforeLogout: clearSessionUi,
  api: createSyncApi(io, access, failure, disconnect),
});
bindAccessControls(io, access, activate, on, show);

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
  if (nextId && nextId !== state.detailTarget?.id) void openDetail(nextId, true);
});

function switchDetailTab(nextTab) {
  if (state.detailTab === nextTab) return;
  stopTracking({ clearNotice: true });
  closeServerScopedDialogs();
  state.detailTab = nextTab;
  syncDetailTabSelection();
  if (state.detailStatus !== "error") void loadDetail({ reuse: true });
}

const detailTabButtons = [...document.querySelectorAll("[data-detail-tab]")];
for (const btn of detailTabButtons) {
  btn.addEventListener("click", () => switchDetailTab(btn.dataset.detailTab));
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
    target.focus();
    switchDetailTab(target.dataset.detailTab);
  });
}

on("detail-edit-btn", "click", () => {
  const srv = getReadyDetailServer();
  if (!srv || state.detailActionBusy) return;
  openServerDialog(structuredClone(srv));
});

async function runServerAction(srv, request, onSuccess) {
  const target = state.detailTarget;
  if (getReadyDetailServer() !== srv || state.detailActionBusy) return;
  state.detailActionBusy = true;
  setDetailActionButtons(srv);
  try {
    let result;
    try {
      result = await request();
    } catch (err) {
      if (state.detailTarget === target) show(err);
      return;
    }
    if (state.detailTarget === target && getReadyDetailServer()?.id === srv.id) await onSuccess(result);
  } finally {
    if (state.detailTarget === target) {
      state.detailActionBusy = false;
      setDetailActionButtons(getReadyDetailServer());
    }
  }
}

on("detail-enroll-btn", "click", () => {
  const srv = getReadyDetailServer();
  if (!srv || srv.is_local || state.detailActionBusy) return;
  return runServerAction(srv,
    () => probeApi(`/probe/api/servers/${encodeURIComponent(srv.id)}/enrollment`, "POST", {}),
    openEnrollDialog,
  );
});

on("detail-revoke-btn", "click", () => {
  const srv = getReadyDetailServer();
  if (!srv || srv.is_local || srv.revoked || state.detailActionBusy) return;
  if (!confirm(`撤销「${srv.name}」的 Agent 凭据？`)) return;
  return runServerAction(srv,
    () => probeApi(`/probe/api/servers/${encodeURIComponent(srv.id)}/revoke`, "POST", {}),
    () => {
      notice(`已撤销「${srv.name}」的凭据。`, { tone: "ok" });
      return loadDetail();
    },
  );
});

on("detail-delete-btn", "click", () => {
  const srv = getReadyDetailServer();
  if (!srv || srv.is_local || state.detailActionBusy) return;
  if (!confirm(`移除「${srv.name}」及其全部探针历史？`)) return;
  return runServerAction(srv,
    () => probeApi(`/probe/api/servers/${encodeURIComponent(srv.id)}`, "DELETE"),
    async () => {
      switchView("overview");
      await loadOverview();
      if (state.view === "overview" && io.session) notice(`已移除「${srv.name}」。`, { tone: "ok" });
    },
  );
});

bindDialogControls({
  onSubmitServer: async ({ mode, id, payload }) => {
    if (mode === "create") {
      const session = io.session;
      const res = await probeApi("/probe/api/servers", "POST", payload);
      if (session !== io.session) return null;
      notice(`已添加 ${res.id}。`, { tone: "ok" });
      if (state.view === "overview") void loadOverview().catch(show);
      else {
        state.overviewData = null;
        if (state.view === "detail") {
          const target = state.detailTarget;
          void probeApi("/probe/api/overview").then((data) => {
            if (state.detailTarget !== target || session !== io.session) return;
            state.overviewData = data;
            syncDetailServerSwitch(target.id);
          }).catch(show);
        }
      }
      return { enroll: res };
    } else {
      const own = io.session;
      const target = state.detailTarget;
      if (state.view === "detail" && getReadyDetailServer()?.id !== id) throw failure("server_not_found");
      await probeApi(`/probe/api/servers/${encodeURIComponent(id)}`, "PUT", payload);
      if (io.session !== own) return null;
      syncOverviewServer(id, payload);
      if (state.detailTarget !== target) return null;
      notice("已保存。", { tone: "ok" });
      if (target) {
        const srv = getReadyDetailServer();
        if (srv) srv.name = payload.name;
        $("detail-name").textContent = payload.name;
        syncDetailServerSwitch(id);
        await loadDetail({ profileOnly: true });
      }
      return null;
    }
  },
  onConfirmSpeedtest: async (preset, serverId) => {
    const srv = getReadyDetailServer();
    if (!srv || state.detailTab !== "network" || !serverId || srv.id !== serverId) {
      throw failure("server_not_found");
    }
    if (tracking) throw new Error("请等待当前检测结束。");
    await submitMeasurement("speedtest", { preset, confirm_traffic: true });
  },
});

window.addEventListener("personal-hub-display-zone", () => {
  if (getReadyDetailServer()) drawDetail();
  else if (state.view === "overview" && state.overviewData) renderOverview(state.overviewData, state, handleOpenServer);
});

io.lock();
