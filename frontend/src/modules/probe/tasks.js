// Task submission, event-driven long-polling, cancellation, and incremental result merging.
import { formatTaskLabel, taskStateLabel } from "./format.js";
import {
  renderPending,
  setServiceBusy,
  updateActiveTasksSection,
  updateDetailSubtitle,
  updateDiskMounts,
  updateIpSection,
  updateNetQualitySection,
  updateServiceRows,
  updateSpeedtestSection,
  updateSummaryStats,
} from "./detail.js";

export function createTaskController({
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
}) {
  let tracking = null;

  function restoreBusy() {
    if (!tracking) return;
    setButtonsBusy(true, tracking.actionKey);
    if (tracking.serviceBusy !== undefined) setServiceBusy(tracking.serviceBusy, true);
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
      drawDetail();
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
      server.online = true;
      updateDetailSubtitle(detail);
      if (state.detailTab === "summary") {
        updateSummaryStats(detail, true);
        updateDiskMounts(detail);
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
      if (range !== state.netRange) return;
      page.netQuality = series;
      if (state.detailTab === "network") {
        updateNetQualitySection(series, range, false, page.actions.onNetRange, true);
      }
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
        if (state.detailTab === "services") updateIpSection(current.detail, true);
      }
      stopTracking({ clearNotice: false });
      const ok = freshRows.some((row) => row.status === "ok");
      notice(ok ? "网络属性已更新。" : "未获取到网络属性。", { tone: ok ? "ok" : "info" });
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

  async function submitMeasurement(task, extra = {}, onAccepted) {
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
    job.actionKey = actionKey;
    restoreBusy();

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
      accepted = await probeApi(path + (quality ? "/refresh" : ""), "POST", quality ? postExtra : { task, ...postExtra }, signal);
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
        notice("正在查询网络属性…", {
          tone: "working", persist: true,
          cancelAction: () => {
            stopTracking();
            notice("已停止等待，服务器仍可能完成属性查询。");
          },
        });
        await trackIpQuality(job, page, accepted, targetFamilies, signal);
        return;
      }

      if (accepted.server_id !== page.server.id || !accepted.task_id) throw failure("invalid_response");
      job.id = accepted.task_id;
      onAccepted?.();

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
      if (onAccepted && !job.id) throw err;
      notice(err.message || `${label}失败。`, { tone: "error" });
    }
  }

  return {
    stopTracking,
    restoreBusy,
    isTracking: () => Boolean(tracking),
    activeTaskId: () => tracking?.id || null,
    removeActiveTask,
    submitMeasurement,
  };
}
