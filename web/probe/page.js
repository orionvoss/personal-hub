import { $, bindErrors } from "/assets/shared/dom.js";
import { createAccess, bindAccessControls } from "/assets/shared/access.js";
import { createSyncApi, requestJSON } from "/assets/shared/requests.js";
import { renderOverview } from "./overview.js";
import { renderDetailError, renderDetailLoading, renderDetailView, updateServiceRows, renderPending } from "./detail.js";
import { renderCompareView } from "./compare.js";
import { renderSettingsView } from "./settings.js";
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
    notes_too_long: "备注最多 1502 个字符。",
    already_registered: "设备已接入。重新绑定前请先确认并撤销原凭据。",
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
let refreshSeq = 0;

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

function invalidateDetailRequest() {
  detailReqSeq++;
  detailAbort?.abort();
  detailAbort = null;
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
    const suffix = item.revoked ? "已撤销" : item.online ? "" : item.registered || item.is_local ? "未连接" : "待接入";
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
  enrollBtn.title = server.registered ? "已接入，重新绑定需先撤销原凭据" : "";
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
  stopTracking();
  if (statusSource === "detail") status("已连接探针面板。");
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

async function loadDetail({ profileOnly = false, reuse = false } = {}) {
  const own = io.session;
  const target = state.detailTarget;
  if (!target || !own || state.view !== "detail") return false;
  const { id } = target;
  const sameServerReady = !!getReadyDetailServer();
  if (!sameServerReady) {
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
  const cached = state.detailData;
  const tab = state.detailTab;
  const base = "/probe/api/servers/" + encodeURIComponent(id);
  const readSeries = (name, range, old) => (reuse || profileOnly) && old?.range === range
    ? old : probeApi(base + "/" + name + "?range=" + range, "GET", undefined, signal);

  try {
    if (!state.overviewData) {
      const ov = await probeApi("/probe/api/overview", "GET", undefined, signal);
      if (!isCurrentRequest()) return false;
      state.overviewData = ov;
      if (!sameServerReady) resetDetailHeader(id, "loading");
    }
    const [detail, metricsSeries, netQuality] = await Promise.all([
      reuse && cached ? cached.detail : probeApi(base, "GET", undefined, signal),
      tab === "summary" ? readSeries("metrics", reqMetricsRange, cached?.metricsSeries) : null,
      tab === "network" ? readSeries("net-quality", reqNetRange, cached?.netQuality) : null,
    ]);
    if (!isCurrentRequest()) return false;
    if (detail.server?.id !== id || (tab === "summary" && metricsSeries?.server_id !== id)
      || (tab === "network" && netQuality?.server_id !== id)) throw failure("invalid_response");

    const page = { server: detail.server, detail, metricsSeries, netQuality, base };
    state.detailData = page;
    state.detailStatus = "ready";
    syncOverviewServer(id, detail.server);
    syncDetailServerSwitch(id);
    // Only the rendered controls can start an action. A same-server refresh may
    // replace those controls while a POST is in flight without invalidating its result.
    const isCurrentReady = () => isCurrentVisit() && getReadyDetailServer()?.id === id;
    const isRendered = () => state.detailTab === tab && state.detailData === page && isCurrentReady();

    page.actions = {
      onMetricsRange: (r) => {
        if (!isRendered() || state.metricsRange === r) return;
        state.metricsRange = r;
        void loadDetail({ reuse: true });
      },
      onNetRange: (r) => {
        if (!isRendered() || state.netRange === r) return;
        state.netRange = r;
        void loadDetail({ reuse: true });
      },
      triggerTask: (task, extra = {}) => {
        if (isRendered()) void submitMeasurement(task, extra).catch(show);
      },
      cancelTask: async (taskId) => {
        if (!isRendered()) return;
        try {
          await probeApi(base + "/tasks/" + encodeURIComponent(taskId) + "/cancel", "POST", {});
          if (!isCurrentReady() || tab !== state.detailTab) return;
          if (tracking?.id === taskId) stopTracking();
          removeActiveTask(taskId);
          notice("已请求取消任务。");
        } catch (err) { if (isCurrentReady()) show(err); }
      },
      refreshIpQuality: () => {
        if (isRendered()) void submitMeasurement("ip_quality").catch(show);
      },
      openSpeedtest: () => {
        if (isRendered()) openSpeedtestDialog(page.server);
      },
    };
    drawDetail();
    setDetailActionButtons(detail.server);
    if (statusSource === "detail") status("探针数据已更新。");
    return true;
  } catch (err) {
    if (err?.aborted || !isCurrentRequest()) return false;
    controller?.abort();
    stopTracking();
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
  renderDetailView({ ...state.detailData, activeTab: state.detailTab,
    metricsRange: state.metricsRange, netRange: state.netRange });
}

let tracking = null;
function stopTracking() {
  if (!tracking) return;
  clearTimeout(tracking.timer);
  clearTimeout(tracking.deadline);
  tracking.controller.abort();
  tracking = null;
  notice("");
}

function removeActiveTask(id) {
  const page = state.detailData;
  page.detail.tasks = (page.detail.tasks || []).filter(t => t.task_id !== id);
  if (state.detailTab === "network") drawDetail();
  else renderPending(page.detail);
}

// A job owns its POST, short-lived reads and deadline. Navigating only stops
// browser tracking. The server task is cancelled exclusively by the cancel button.
async function submitMeasurement(task, extra = {}) {
  if (tracking) {
    notice("已有检测在跟踪中，请稍候。");
    return;
  }
  const page = state.detailData;
  const quality = task === "ip_quality";
  const path = page.base + (quality ? "/ip-quality" : "/tasks");
  const job = { controller: new AbortController() };
  tracking = job;
  const signal = job.controller.signal;
  job.deadline = setTimeout(() => {
    if (tracking !== job) return;
    stopTracking();
    notice("跟踪超时，已保留原值。可手动刷新查看任务进度。", true);
  }, 180_000);
  let accepted;
  try {
    accepted = await probeApi(path + (quality ? "/refresh" : ""), "POST", quality ? {} : { task, ...extra }, signal);
    if (tracking !== job) return;
    if (quality && !accepted.started_families.length) {
      stopTracking();
      notice("暂无已确认的公网 IP，或查询正在进行。");
      return;
    }
    if (!quality) {
      if (accepted.server_id !== page.server.id || !accepted.task_id) throw failure("invalid_response");
      job.id = accepted.task_id;
      if (state.detailTab === "network") {
        state.detailData.detail.tasks.unshift({ ...accepted, task: { type: task } });
        drawDetail();
      }
    }
    notice("已提交，正在等待检测结果。");
  } catch (err) {
    if (tracking !== job) return;
    stopTracking();
    throw err;
  }

  const check = async () => {
    try {
      const data = await probeApi(quality ? path : path + "/" + encodeURIComponent(job.id), "GET", undefined, signal);
      if (tracking !== job) return;
      const current = state.detailData;
      if (quality) {
        const versions = accepted.started_families;
        if (versions.some(v => current.server["ipv" + v] !== accepted.addresses[v])) {
          throw new Error("地址已变化，请刷新确认。");
        }
        const rows = data.current.filter(r => versions.includes(r.ip_version)
          && r.ip === accepted.addresses[r.ip_version] && r.snapshot_id > accepted.after);
        if (!versions.every(v => rows.some(r => r.ip_version === v))) return schedule();
        invalidateDetailRequest();
        const q = current.detail.ip_quality;
        q.current = q.current.filter(r => !versions.includes(r.ip_version)).concat(rows);
        drawDetail();
      } else {
        if (data.server_id !== page.server.id || data.task_id !== job.id) throw failure("invalid_response");
        if (["pending", "dispatched", "running"].includes(data.state)) return schedule();
        if (data.state !== "completed") {
          removeActiveTask(job.id);
          throw new Error(data.state === "cancelled" ? "任务已取消。" : data.message || "任务失败，已保留原值。");
        }
        // Discard older snapshots before applying the result, including while fetching its series.
        invalidateDetailRequest();
        await applyResult(task, data.result, signal, extra);
        if (tracking !== job) return;
        removeActiveTask(job.id);
      }
      stopTracking();
      notice("已收到检测结果。");
    } catch (err) {
      if (tracking !== job) return;
      stopTracking();
      notice(err.message, true);
    }
  };
  const schedule = () => { job.timer = setTimeout(check, 4000); };
  schedule();
}

async function applyResult(task, result, signal, extra) {
  const page = state.detailData;
  const { detail, server, base } = page;
  if (task === "service_check") {
    const checks = result?.service_checks?.filter(c => (!extra.service_id || extra.service_id === c.service_id)
      && (!extra.ip_version || extra.ip_version === c.ip_version));
    if (!checks?.length) throw new Error("未收到服务结果，已保留原值。");
    detail.service_checks = detail.service_checks.filter(old =>
      !checks.some(c => c.service_id === old.service_id && c.ip_version === old.ip_version)).concat(checks);
    updateServiceRows(checks);
    return;
  }
  if (task === "public_ip") {
    const obs = result.public_ips;
    for (const v of [4, 6]) {
      const key = "ipv" + v;
      if (obs[key] && obs[key] !== server[key]) {
        detail.ip_quality.current = detail.ip_quality.current.filter(r => r.ip_version !== v);
        detail.service_checks = detail.service_checks.filter(r => r.ip_version !== v);
        server[key] = obs[key];
      }
      server[key + "_error"] = obs[key + "_error"];
    }
    server.local_ipv6 = obs.local_ipv6;
    server.ipv6_source = obs.ipv6_source;
  } else if (task === "speedtest") {
    const run = result.speedtest;
    if (run.task_id !== tracking.id) throw failure("invalid_response");
    detail.speedtests = [{ ...run, created_at: result.created_at },
      ...detail.speedtests.filter(s => s.task_id !== run.task_id)];
    return;
  } else {
    const net = task === "net_quality";
    const range = net ? state.netRange : state.metricsRange;
    const series = await probeApi(base + (net ? "/net-quality" : "/metrics") + "?range=" + range, "GET", undefined, signal);
    if (signal.aborted) return;
    if (series.server_id !== server.id) throw failure("invalid_response");
    if (state.detailData !== page) throw new Error("当前视图已变化，请刷新查看结果。");
    if (net) {
      page.netQuality = series;
      return;
    }
    page.metricsSeries = series;
    detail.latest_metrics = result.latest_metrics;
    detail.latest_disk = result.latest_disk ?? result.latest_metrics;
    detail.latest_rates = result.latest_rates ?? detail.latest_rates;
  }
  drawDetail();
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
  if (!io.session) return;
  // Navigation can supersede a manual refresh. Only its latest owner may unlock the toolbar.
  const seq = ++refreshSeq;
  io.busy = true;
  io.lock();
  try {
    if (state.view === "overview") await loadOverview();
    else if (state.view === "detail") return await loadDetail();
    else if (state.view === "compare") await loadCompare();
    else if (state.view === "settings") await loadSettings();
    if (seq === refreshSeq) status("探针数据已更新。");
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

const detailTabButtons = [...document.querySelectorAll("[data-detail-tab]")];
for (const btn of detailTabButtons) {
  btn.addEventListener("click", () => {
    if (state.detailTab === btn.dataset.detailTab) return;
    stopTracking();
    closeServerScopedDialogs();
    state.detailTab = btn.dataset.detailTab;
    syncDetailTabSelection();
    if (state.detailStatus !== "error") void loadDetail({ reuse: true });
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
    stopTracking();
    closeServerScopedDialogs();
    state.detailTab = target.dataset.detailTab;
    target.focus();
    syncDetailTabSelection();
    if (state.detailStatus !== "error") void loadDetail({ reuse: true });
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
  if (!confirm(`确定撤销服务器「${srv.name}」（${srv.id}）的 Agent 凭据？撤销后将立即拒绝其上报。`)) return;
  return runServerAction(srv,
    () => probeApi(`/probe/api/servers/${encodeURIComponent(srv.id)}/revoke`, "POST", {}),
    () => {
      notice(`已撤销服务器「${srv.name}」的 Agent 凭据。`);
      return loadDetail();
    },
  );
});

on("detail-delete-btn", "click", () => {
  const srv = getReadyDetailServer();
  if (!srv || srv.is_local || state.detailActionBusy) return;
  if (!confirm(`确定移除服务器「${srv.name}」（${srv.id}）及其所有探针历史数据？`)) return;
  return runServerAction(srv,
    () => probeApi(`/probe/api/servers/${encodeURIComponent(srv.id)}`, "DELETE"),
    async () => {
      switchView("overview");
      await loadOverview();
      if (state.view === "overview" && io.session) notice(`已移除服务器「${srv.name}」。`);
    },
  );
});

bindDialogControls({
  onSubmitServer: async ({ mode, id, payload }) => {
    if (mode === "create") {
      const session = io.session;
      const res = await probeApi("/probe/api/servers", "POST", payload);
      if (session !== io.session) return null;
      notice(`已添加服务器 ${res.id}，请完成 Agent 注册。`);
      if (state.view === "overview") void loadOverview().catch(show);
      else {
        state.overviewData = null;
        if (state.view === "detail") {
          const target = state.detailTarget;
          void probeApi("/probe/api/overview").then(data => {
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
      notice("已更新服务器信息。");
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
    if (tracking) throw new Error("请等待当前检测结束后再确认测速。");
    await submitMeasurement("speedtest", { preset, confirm_traffic: true });
  },
});

window.addEventListener("personal-hub-display-zone", () => {
  if (getReadyDetailServer()) drawDetail();
  else if (state.view === "overview" && state.overviewData) renderOverview(state.overviewData, state, handleOpenServer);
});

io.lock();
