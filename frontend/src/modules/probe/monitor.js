import { node } from "./dom.js";
import { failure } from "./api";
import { createDialogs } from "./dialogs.js";
import { subscribeDisplayZone } from "@/core/preferences";
import { renderOverview } from "./overview.js";
import {
  renderDetailError,
  renderDetailLoading,
  renderDetailView,
  updateNetQualitySection,
  updateSummaryChart,
} from "./detail.js";
import { createTaskController } from "./tasks.js";
import { renderSettingsView } from "./settings.js";

// All mutable state and listeners belong to one authenticated route mount.
export function mountMonitor(root, session, request, confirmAction) {
  const lifetime = new AbortController();
  let visit = new AbortController();
  let scrollFrame = 0;
  const io = { session, busy: false };
  const $ = (id) => root.querySelector("#" + id);
  const ask = (title, description) => confirmAction(title, description, visit.signal);
  const {
    bindDialogControls, clearAllDialogs, closeServerScopedDialogs,
    openEnrollDialog, openServerDialog, openSpeedtestDialog,
  } = createDialogs($, lifetime.signal);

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
    if (!text || !io.session) {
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
    if (!io.session) return;
    notice(error.message, { tone: "error" });
  };
  function listen(element, type, action) {
    element.addEventListener(type, async (event) => {
      try {
        await action(event);
      } catch (error) {
        show(error);
      }
    }, { signal: lifetime.signal });
  }

  const on = (id, type, action) => listen($(id), type, action);

  const state = {
    view: "overview", // overview | detail | settings
    statusFilter: "all",
    sort: "order",
    savedScrollY: 0,
    detailTarget: null, // A new object on every visit, including A → B → A.
    detailStatus: "idle", // idle | loading | ready | error
    detailActionBusy: false,
    detailTab: "summary",
    metricsRange: "24h",
    netRange: "24h",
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

  function setButtonsBusy(busy, activeLabel) {
    for (const button of root.querySelectorAll("[data-probe-action]")) {
      // Keep the focused retest button focusable during an incremental update.
      button.setAttribute("aria-disabled", String(busy));
      button.setAttribute("aria-busy", String(busy && button.dataset.probeAction === activeLabel));
    }
  }
  root.addEventListener("click", (event) => {
    if (event.target.closest('[data-probe-action][aria-disabled="true"]')) {
      event.preventDefault();
      event.stopPropagation();
    }
  }, { capture: true, signal: lifetime.signal });

  function probeApi(path, method = "GET", body, externalSignal) {
    const signals = [session.controller.signal, lifetime.signal, visit.signal];
    if (externalSignal) signals.push(externalSignal);
    return request(path, method, body, AbortSignal.any(signals));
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
    const locked = state.detailActionBusy || io.busy;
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
    $("detail-subtitle").removeAttribute("title");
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
    for (const btn of root.querySelectorAll("[data-detail-tab]")) {
      btn.tabIndex = btn.dataset.detailTab === state.detailTab ? 0 : -1;
      btn.setAttribute("aria-selected", String(btn.dataset.detailTab === state.detailTab));
    }
  }

  function handleOpenServer(serverId) {
    void openDetail(serverId, false);
  }

  function lock() {
    $("probe-add-btn").disabled = !io.session || io.busy;
    setDetailActionButtons(getReadyDetailServer());
  }

  function endVisit() {
    visit.abort();
    visit = new AbortController();
    cancelAnimationFrame(scrollFrame);
    stopTracking();
    notice("");
    invalidateDetailRequest();
    viewReqSeq++;
    viewAbort?.abort();
    refreshSeq++;
    io.busy = false;
    state.detailActionBusy = false;
    lock();
  }

  function dispose() {
    if (lifetime.signal.aborted) return;
    lifetime.abort();
    unsubscribe();
    io.session = null;
    endVisit();
    clearAllDialogs();
    state.detailTarget = state.detailData = state.overviewData = null;
    $("probe-cards").replaceChildren();
    $("view-settings").replaceChildren();
    resetDetailHeader();
    root.hidden = true;
  }

  function switchView(nextView) {
    endVisit();
    if (nextView !== "detail") {
      closeServerScopedDialogs();
      state.detailTarget = null;
      state.detailData = null;
      state.detailStatus = "idle";
      state.detailActionBusy = false;
      resetDetailHeader(null, "idle");
    }
    state.view = nextView;
    for (const name of ["overview", "detail", "settings"]) {
      $("view-" + name).hidden = name !== nextView;
    }
    $("probe-filter-row").hidden = nextView !== "overview";
    $("probe-counts").hidden = nextView !== "overview";
    $("probe-add-btn").hidden = nextView !== "overview";
    for (const btn of root.querySelectorAll("[data-probe-view]")) {
      const active = btn.dataset.probeView === (nextView === "detail" ? "overview" : nextView);
      btn.setAttribute("aria-pressed", String(active));
    }
  }

  async function loadOverview() {
    const own = io.session;
    const { seq, signal } = nextViewSignal();
    const data = await probeApi("/probe/api/overview", "GET", undefined, signal);
    if (seq !== viewReqSeq || io.session !== own || state.view !== "overview") return;
    state.overviewData = data;
    renderOverview(data, state, handleOpenServer);
  }

  async function returnToOverview() {
    notice("");
    switchView("overview");
    if (state.overviewData) {
      renderOverview(state.overviewData, state, handleOpenServer);
      window.scrollTo({ top: state.savedScrollY, behavior: "instant" });
    }
    try {
      await loadOverview();
    } catch (err) {
      show(err);
      return;
    }
    if (!state.overviewData || state.view !== "overview") return;
    scrollFrame = requestAnimationFrame(() => window.scrollTo({ top: state.savedScrollY, behavior: "instant" }));
  }

  async function openDetail(serverId, keepTab) {
    if (!serverId || !io.session) return false;
    if (state.view === "overview") state.savedScrollY = window.scrollY;
    notice("");
    closeServerScopedDialogs();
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

  function makeDetailActions(page, isCurrentReady, isRendered) {
    return {
      onMetricsRange: (r) => {
        if (!isRendered() || state.metricsRange === r) return;
        state.metricsRange = r;
        page.metricsSeries = null;
        void fetchMetricsSeries(page, r, isCurrentReady);
      },
      onNetRange: (r) => {
        if (!isRendered() || state.netRange === r) return;
        state.netRange = r;
        page.netQuality = null;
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
          if (tasks.activeTaskId() === taskId) tasks.stopTracking({ clearNotice: false });
          tasks.removeActiveTask(taskId);
          notice("任务已取消。", { tone: "ok" });
        } catch (err) {
          if (isCurrentReady()) show(err);
        }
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
          const panel = $("probe-summary-chart-panel");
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
    const series = nextSeriesSignal();
    const isCurrentVisit = () => io.session === own && state.view === "detail" && state.detailTarget === target;
    const isCurrentRequest = () => isCurrentVisit() && seq === detailReqSeq;
    const reqMetricsRange = state.metricsRange;
    const reqNetRange = state.netRange;
    const tab = state.detailTab;
    const base = "/probe/api/servers/" + encodeURIComponent(id);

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
        ? probeApi(base + "/metrics?range=" + reqMetricsRange, "GET", undefined, series.signal).catch((err) => ({ __err: err }))
        : Promise.resolve(null);
      const netPromise = needNet
        ? probeApi(base + "/net-quality?range=" + reqNetRange, "GET", undefined, series.signal).catch((err) => ({ __err: err }))
        : Promise.resolve(null);

      const detail = await detailPromise;
      if (!isCurrentRequest()) return false;
      if (detail.server?.id !== id) throw failure("invalid_response");

      if (cached) {
        detail.family = cached.detail.family;
        detail.netFamily = cached.detail.netFamily;
      }
      const page = {
        server: detail.server,
        detail,
        metricsSeries: cached?.metricsSeries?.range === reqMetricsRange ? cached.metricsSeries : null,
        netQuality: cached?.netQuality?.range === reqNetRange ? cached.netQuality : null,
        base,
      };
      state.detailData = page;
      state.detailStatus = "ready";
      syncOverviewServer(id, detail.server);
      syncDetailServerSwitch(id);

      const isCurrentReady = () => isCurrentVisit() && getReadyDetailServer()?.id === id;
      const isRendered = () => state.detailTab === tab && state.detailData === page && isCurrentReady();
      page.actions = makeDetailActions(page, isCurrentReady, isRendered);

      renderDetailView({
        ...page,
        metricsLoading: needMetrics && page.metricsSeries?.range !== reqMetricsRange,
        netLoading: needNet && page.netQuality?.range !== reqNetRange,
        activeTab: tab,
        metricsRange: reqMetricsRange,
        netRange: reqNetRange,
      });
      setDetailActionButtons(detail.server);

      if (needMetrics) {
        void metricsPromise.then((res) => {
          if (!res || series.seq !== seriesReqSeq || !isCurrentReady() || state.detailData !== page) return;
          if (res.__err) {
            if (!res.__err.aborted) show(res.__err);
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
          if (!res || series.seq !== seriesReqSeq || !isCurrentReady() || state.detailData !== page) return;
          if (res.__err) {
            if (!res.__err.aborted) show(res.__err);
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
      controller.abort();
      seriesAbort?.abort();
      stopTracking({ clearNotice: true });
      state.detailStatus = "error";
      state.detailData = null;
      closeServerScopedDialogs();
      resetDetailHeader(id, "error");
      renderDetailError($("detail-body"), {
        serverLabel: knownServerName(id),
        onRetry: () => { notice(""); void loadDetail(); },
        onBack: () => { void returnToOverview(); },
      });
      show(err);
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
    tasks.restoreBusy();
  }

  const tasks = createTaskController({
    state,
    io,
    probeApi,
    failure,
    notice,
    setButtonsBusy,
    invalidateDetailRequest,
    syncOverviewServer,
    drawDetail,
    fetchMetricsSeries,
  });
  const { stopTracking, submitMeasurement } = tasks;

  async function loadSettings() {
    const own = io.session;
    const { seq, signal } = nextViewSignal();
    const data = await probeApi("/probe/api/settings", "GET", undefined, signal);
    if (seq !== viewReqSeq || io.session !== own || state.view !== "settings") return;
    renderSettingsView($("view-settings"), data, {
      show, ask,
      onSaveConfig: async (cfg) => {
        const res = await probeApi("/probe/api/settings", "PUT", cfg);
        notice(`已保存设置（v${res.config_version}）。`, { tone: "ok" });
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
    stopTracking({ clearNotice: true });
    notice("");
    const seq = ++refreshSeq;
    io.busy = true;
    lock();
    try {
      if (state.view === "overview") await loadOverview();
      else if (state.view === "detail") await loadDetail();
      else if (state.view === "settings") await loadSettings();

    } catch (err) {
      if (seq === refreshSeq) show(err);
    } finally {
      if (seq === refreshSeq) {
        io.busy = false;
        lock();
      }
    }
  }

  for (const btn of root.querySelectorAll("[data-probe-view]")) {
    listen(btn, "click", async () => {
      const v = btn.dataset.probeView;
      if (v === "overview" && state.view === "detail") return returnToOverview();
      switchView(v);
      await refreshCurrent();
    });
  }

  for (const pill of root.querySelectorAll("[data-status-filter]")) {
    listen(pill, "click", () => {
      state.statusFilter = pill.dataset.statusFilter;
      if (state.overviewData) renderOverview(state.overviewData, state, handleOpenServer);
    });
  }

  on("probe-sort", "change", () => {
    state.sort = $("probe-sort").value;
    if (state.overviewData) renderOverview(state.overviewData, state, handleOpenServer);
  });

  on("probe-add-btn", "click", () => openServerDialog(null));

  on("detail-back", "click", returnToOverview);

  on("detail-server-switch", "change", () => {
    const nextId = $("detail-server-switch").value;
    if (nextId && nextId !== state.detailTarget?.id) void openDetail(nextId, true);
  });

  function switchDetailTab(nextTab) {
    if (state.detailTab === nextTab) return;
    endVisit();
    closeServerScopedDialogs();
    state.detailTab = nextTab;
    syncDetailTabSelection();
    if (state.detailStatus !== "error") void loadDetail({ reuse: true });
  }

  const detailTabButtons = [...root.querySelectorAll("[data-detail-tab]")];
  for (const btn of detailTabButtons) {
    listen(btn, "click", () => switchDetailTab(btn.dataset.detailTab));
    listen(btn, "keydown", (event) => {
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

  on("detail-revoke-btn", "click", async () => {
    const srv = getReadyDetailServer();
    if (!srv || srv.is_local || srv.revoked || state.detailActionBusy) return;
    if (!await ask("撤销凭据", `撤销「${srv.name}」的 Agent 凭据？`)) return;
    return runServerAction(srv,
      () => probeApi(`/probe/api/servers/${encodeURIComponent(srv.id)}/revoke`, "POST", {}),
      () => {
        notice(`已撤销「${srv.name}」的凭据。`, { tone: "ok" });
        return loadDetail();
      },
    );
  });

  on("detail-delete-btn", "click", async () => {
    const srv = getReadyDetailServer();
    if (!srv || srv.is_local || state.detailActionBusy) return;
    if (!await ask("移除节点", `移除「${srv.name}」及其全部探针历史？`)) return;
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
        void loadOverview().catch(show);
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
    onConfirmSpeedtest: async (preset, serverId, onAccepted) => {
      const srv = getReadyDetailServer();
      if (!srv || state.detailTab !== "network" || !serverId || srv.id !== serverId) {
        throw failure("server_not_found");
      }
      if (tasks.isTracking()) throw new Error("请等待当前检测结束。");
      await submitMeasurement("speedtest", { preset, confirm_traffic: true }, onAccepted);
    },
  });

  const unsubscribe = subscribeDisplayZone(() => {
    if (getReadyDetailServer() && state.detailTab === "traffic") void refreshCurrent();
    else if (getReadyDetailServer()) drawDetail();
    else if (state.view === "overview" && state.overviewData) renderOverview(state.overviewData, state, handleOpenServer);
  });

  const compact = window.matchMedia("(max-width: 600px)");
  listen(compact, "change", () => {
    if (getReadyDetailServer() && ["summary", "network", "traffic"].includes(state.detailTab)) drawDetail();
  });
  root.hidden = false;
  switchView("overview");
  void refreshCurrent();
  return { refresh: refreshCurrent, dispose };
}
