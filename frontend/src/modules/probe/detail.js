import { node } from "./dom.js";
import { buildLineChart, buildTrafficBarChart } from "./charts.js";
import {
  carrierLabel,
  cycleLabel,
  formatBytes,
  formatCycleRange,
  formatDateTime,
  formatMs,
  formatPct,
  formatRelativeTime,
  formatSpeed,
  formatTaskLabel,
  formatUptime,
  netStatusLabel,
  regionLabel,
  speedtestPresetLabel,
  speedtestStatusMeta,
  taskStateLabel,
  trafficModeLabel,
} from "./format.js";
import {
  addressLines,
  addressNote,
  families,
  flashUpdated,
  kvItem,
  renderServicesTab,
  setServiceBusy,
  updateIpSection,
  updateServiceRows,
} from "./detail-checks.js";

export { setServiceBusy, updateIpSection, updateServiceRows };

function statBox(label, value, sub = "", title = "") {
  const b = node("div", undefined, "probe-stat-box");
  if (title) b.title = title;
  b.append(node("div", label, "probe-stat-label"), node("div", value, "probe-stat-value"));
  if (sub) b.append(node("div", sub, "meta"));
  return b;
}

function rangeButtons(current, onSelect) {
  const wrap = node("div", undefined, "probe-range-btns");
  for (const [val, label] of [["24h", "24h"], ["7d", "7d"], ["30d", "30d"]]) {
    const btn = node("button", label, current === val ? "is-active" : "");
    btn.type = "button";
    btn.onclick = () => onSelect(val);
    wrap.append(btn);
  }
  return wrap;
}

function statusTextOf(s) {
  return s.revoked ? "已撤销" : s.online ? "在线" : s.registered || s.is_local ? "离线" : "待接入";
}

export function updateDetailSubtitle(detail) {
  const s = detail.server;
  const si = detail.static_info;
  const sub = document.getElementById("detail-subtitle");
  if (!sub) return;
  const parts = [
    statusTextOf(s),
    si ? si.os_name : "等待上报",
    s.is_local ? "本机" : (s.agent_version ? "v" + s.agent_version : ""),
    s.last_seen_at ? formatRelativeTime(s.last_seen_at, detail.server_time) : "从未联系",
  ].filter(Boolean);
  const dot = node("span", "", "probe-status-dot " + (s.online ? "is-online" : "is-offline"));
  sub.replaceChildren(dot, document.createTextNode(parts.join(" · ")));
  sub.title = s.last_seen_at ? "最近联系：" + formatDateTime(s.last_seen_at) : "";
}

export function renderDetailLoading(body, serverLabel) {
  body.replaceChildren();
  const panel = node("div", undefined, "probe-panel probe-state-panel");
  panel.setAttribute("role", "status");
  panel.setAttribute("aria-live", "polite");
  panel.append(node("p", `正在加载「${serverLabel}」…`, "meta"));
  body.append(panel);
}

export function renderDetailError(body, { serverLabel, onRetry, onBack }) {
  body.replaceChildren();
  const panel = node("div", undefined, "probe-panel probe-state-panel is-error");
  panel.setAttribute("role", "alert");
  panel.append(node("h3", `无法加载「${serverLabel}」`));
  const actions = node("div", undefined, "probe-inline-actions");
  const retryBtn = node("button", "重试", "primary");
  retryBtn.type = "button";
  retryBtn.id = "detail-retry-btn";
  retryBtn.onclick = () => onRetry();
  const backBtn = node("button", "返回总览");
  backBtn.type = "button";
  backBtn.id = "detail-error-back-btn";
  backBtn.onclick = () => onBack();
  actions.append(retryBtn, backBtn);
  panel.append(actions);
  body.append(panel);
}

export function renderDetailView({
  detail,
  metricsSeries,
  metricsLoading = false,
  netQuality,
  netLoading = false,
  activeTab,
  metricsRange,
  netRange,
  actions,
}) {
  document.getElementById("detail-name").textContent = detail.server.name;
  updateDetailSubtitle(detail);

  const body = document.getElementById("detail-body");
  const expanded = new Set(Array.from(body.querySelectorAll(".probe-service details[open]"),
    (item) => item.closest(".probe-service").dataset.service));
  const focused = document.activeElement;
  const service = focused?.closest(".probe-service")?.dataset.service;
  body.replaceChildren();

  if (activeTab === "summary") {
    renderSummaryTab(body, detail, metricsSeries, metricsRange, metricsLoading, actions);
  } else if (activeTab === "network") {
    renderNetworkTab(body, detail, netQuality, netRange, netLoading, actions);
  } else if (activeTab === "traffic") {
    renderTrafficTab(body, detail);
  } else if (activeTab === "services") {
    renderServicesTab(body, detail, actions);
    for (const card of body.querySelectorAll(".probe-service")) {
      if (expanded.has(card.dataset.service)) card.querySelector("details").open = true;
      if (service === card.dataset.service) {
        card.querySelector(focused.matches("summary") ? "summary" : ".probe-retest").focus({ preventScroll: true });
      }
    }
  } else if (activeTab === "info") {
    renderInfoTab(body, detail);
  }
  if (activeTab !== "network") renderPending(detail);
}

export function renderPending(detail) {
  document.getElementById("probe-task-progress")?.remove();
  const body = document.getElementById("detail-body");
  const pending = (detail.tasks || []).filter((t) => ["pending", "running", "dispatched"].includes(t.state));
  if (pending.length) {
    const progress = node(
      "p",
      "进行中 · " + pending.map((t) => `${formatTaskLabel(t.task)}（${taskStateLabel(t.state)}）`).join("、"),
      "meta probe-pending-line",
    );
    progress.id = "probe-task-progress";
    body.append(progress);
  }
}

export function updateSummaryStats(detail, flash = false) {
  const grid = document.getElementById("probe-summary-stats");
  if (!grid) return;
  const m = detail.latest_metrics;
  const r = detail.latest_rates;
  const d = detail.latest_disk;
  const diskPct = d?.disk_used_pct ?? m?.disk_used_pct ?? null;
  const diskTotal = d?.disk_total_bytes ?? m?.disk_total_bytes ?? null;
  const diskAvail = d?.disk_avail_bytes ?? m?.disk_avail_bytes ?? null;
  const cpuSub = m
    ? `Steal ${formatPct(m.cpu_steal_pct)} · 负载 ${m.load1}/${m.load5}/${m.load15}`
    : "";
  const cpuTitle = m ? `Steal ${formatPct(m.cpu_steal_pct)} · 负载 ${m.load1} / ${m.load5} / ${m.load15}` : "";
  grid.replaceChildren(
    statBox("CPU", m ? formatPct(m.cpu_pct) : "—", cpuSub, cpuTitle),
    statBox(
      "内存",
      m ? formatPct(m.mem_used_pct) : "—",
      m ? `${formatBytes(m.mem_used_bytes)} / ${formatBytes(m.mem_total_bytes)}` : "",
      "基于 MemAvailable，不含可回收页缓存",
    ),
    statBox(
      "Swap",
      m?.swap_total_bytes === 0 ? "未启用" : formatPct(m?.swap_used_pct),
      m?.swap_total_bytes ? `${formatBytes(m.swap_used_bytes)} / ${formatBytes(m.swap_total_bytes)}` : "",
    ),
    statBox(
      "磁盘",
      diskPct != null ? formatPct(diskPct) : "—",
      diskTotal ? `可用 ${formatBytes(diskAvail)} / ${formatBytes(diskTotal)}` : "",
    ),
    statBox("上行速率", r ? formatSpeed(r.tx_bps) : "—", r ? `${r.interval_secs} 秒均值` : ""),
    statBox("下行速率", r ? formatSpeed(r.rx_bps) : "—", m ? formatUptime(m.uptime_secs) : ""),
  );
  if (flash) flashUpdated(grid);
}

export function updateSummaryChart(metricsSeries, metricsRange, loading, onRange) {
  const panel = document.getElementById("probe-summary-chart-panel");
  if (!panel) return;
  const head = node("div", undefined, "probe-panel-head");
  const titleText = metricsSeries?.resolution ? `资源趋势 · ${metricsSeries.resolution}` : "资源趋势";
  head.append(node("h3", titleText), rangeButtons(metricsRange, onRange));

  const body = node("div", undefined, "probe-section-body");
  if (loading && !metricsSeries) {
    body.append(node("p", "加载趋势图…", "meta"));
  } else {
    const pts = metricsSeries?.points || [];
    body.append(buildLineChart({
      labels: pts.map((p) => p.ts),
      range: metricsRange,
      interval: Math.max(metricsSeries?.sample_interval_secs ?? 120,
        { "24h": 120, "7d": 900, "30d": 3600 }[metricsRange]),
      unit: "%",
      maxY: 100,
      series: [
        { name: "CPU", values: pts.map((p) => p.cpu_pct), lineClass: "probe-line-cpu", dotClass: "probe-legend-cpu" },
        { name: "内存", values: pts.map((p) => p.mem_used_pct), lineClass: "probe-line-mem", dotClass: "probe-legend-mem" },
        { name: "磁盘", values: pts.map((p) => p.disk_used_pct), lineClass: "probe-line-disk", dotClass: "probe-legend-disk" },
      ],
    }));
  }
  panel.replaceChildren(head, body);
  panel.classList.toggle("is-loading", !!loading);
}

export function updateDiskMounts(detail) {
  const host = document.getElementById("probe-disk-mounts");
  if (!host) return;
  const d = detail.latest_disk;
  const m = detail.latest_metrics;
  const diskMounts = d?.disks?.length ? d.disks : (m?.disks || []);
  host.replaceChildren();
  if (!diskMounts.length) {
    host.hidden = true;
    return;
  }
  host.hidden = false;
  host.append(node("h3", "挂载明细"));
  const wrap = node("div", undefined, "probe-table-wrap");
  const table = node("table");
  table.innerHTML = "<thead><tr><th>挂载点</th><th>设备</th><th>类型</th><th>已用</th><th>可用</th><th>总量</th><th>占比</th></tr></thead>";
  const tb = node("tbody");
  for (const dm of diskMounts) {
    const tr = node("tr");
    [dm.mount, dm.device, dm.fs_type, formatBytes(dm.used_bytes), formatBytes(dm.avail_bytes), formatBytes(dm.total_bytes), formatPct(dm.usage_pct)]
      .forEach((v) => tr.append(node("td", v)));
    tb.append(tr);
  }
  table.append(tb);
  wrap.append(table);
  host.append(wrap);
}

function renderSummaryTab(body, detail, metricsSeries, metricsRange, loading, actions) {
  const top = node("div", undefined, "probe-panel");
  const head = node("div", undefined, "probe-panel-head");
  head.append(node("h3", "当前资源"));
  const collectBtn = node("button", "立即采集");
  collectBtn.type = "button";
  collectBtn.dataset.probeAction = "collect_metrics";
  collectBtn.onclick = () => actions.triggerTask("collect_metrics");
  head.append(collectBtn);

  const grid = node("div", undefined, "probe-stat-grid");
  grid.id = "probe-summary-stats";
  top.append(head, grid);
  body.append(top);
  updateSummaryStats(detail, false);

  const chartPanel = node("div", undefined, "probe-panel");
  chartPanel.id = "probe-summary-chart-panel";
  body.append(chartPanel);
  updateSummaryChart(metricsSeries, metricsRange, loading, actions.onMetricsRange);

  const diskPanel = node("div", undefined, "probe-panel");
  diskPanel.id = "probe-disk-mounts";
  body.append(diskPanel);
  updateDiskMounts(detail);
}

export function updateNetQualitySection(netQuality, netRange, loading, onRange, flash = false) {
  const peakHost = document.getElementById("probe-net-peak");
  const chartHost = document.getElementById("probe-net-chart");
  const latestHost = document.getElementById("probe-net-latest");
  const rangeHost = document.getElementById("probe-net-range");
  if (!peakHost || !chartHost || !latestHost) return;

  const allFamilies = netQuality;
  for (const button of document.querySelectorAll("#probe-net-family button")) {
    const family = button.dataset.family;
    button.setAttribute("aria-pressed", String(family === peakHost.dataset.family));
    button.onclick = () => {
      if (family === peakHost.dataset.family) return;
      peakHost.dataset.family = family;
      updateNetQualitySection(allFamilies, netRange, loading, onRange);
    };
  }
  if (peakHost.dataset.family === "6") netQuality = allFamilies?.ipv6;

  if (rangeHost) {
    rangeHost.replaceChildren(rangeButtons(netRange, onRange));
  }

  peakHost.classList.toggle("is-loading", !!loading);
  chartHost.classList.toggle("is-loading", !!loading);
  latestHost.classList.toggle("is-loading", !!loading);

  if (loading && !netQuality) {
    peakHost.replaceChildren(node("p", "加载三网数据…", "meta"));
    chartHost.replaceChildren(node("h3", "延迟趋势"), node("p", "加载中…", "meta"));
    latestHost.replaceChildren(node("h3", "最新观测点"));
    return;
  }

  const peakRows = netQuality?.peak_comparison || [];
  const pWrap = node("div", undefined, "probe-table-wrap");
  const pTable = node("table");
  pTable.innerHTML = "<thead><tr><th>运营商</th><th>晚高峰中位</th><th>晚高峰失败率</th><th>非高峰中位</th><th>非高峰失败率</th><th>样本</th></tr></thead>";
  const ptb = node("tbody");
  for (const row of peakRows) {
    const tr = node("tr");
    const pkFail = row.peak_fail_rate_pct ?? row.peak_loss_pct;
    const offFail = row.offpeak_fail_rate_pct ?? row.offpeak_loss_pct;
    const unm = (row.peak_unmeasurable_samples || 0) + (row.offpeak_unmeasurable_samples || 0);
    const sampleCell = node("td", `${row.peak_samples} / ${row.offpeak_samples}`);
    if (unm) sampleCell.title = `已排除不可测样本 ${unm} 条`;
    tr.append(
      node("td", carrierLabel(row.carrier)),
      node("td", formatMs(row.peak_median_ms)),
      node("td", pkFail != null ? pkFail + "%" : "—"),
      node("td", formatMs(row.offpeak_median_ms)),
      node("td", offFail != null ? offFail + "%" : "—"),
      sampleCell,
    );
    ptb.append(tr);
  }
  pTable.append(ptb);
  pWrap.append(pTable);
  peakHost.replaceChildren(pWrap);
  const excluded = peakRows.reduce((sum, row) =>
    sum + (row.peak_unmeasurable_samples || 0) + (row.offpeak_unmeasurable_samples || 0), 0);
  if (excluded) peakHost.append(node("p", "已排除不可测样本 " + excluded + " 条", "meta"));

  const seriesMap = netQuality?.series || {};
  const tsSet = new Set();
  for (const arr of Object.values(seriesMap)) {
    for (const item of arr) tsSet.add(item.ts);
  }
  const labels = [...tsSet].sort((a, b) => a - b);
  const bucketLookup = (carrier) => {
    const map = new Map();
    for (const item of (seriesMap[carrier] || [])) {
      map.set(item.ts, Number.isFinite(item.median_ms) ? item.median_ms : null);
    }
    return labels.map((ts) => map.has(ts) ? map.get(ts) : null);
  };
  const bSecs = netQuality?.bucket_secs || 300;
  const bLabel = bSecs >= 3600 ? `${bSecs / 3600}h` : `${Math.round(bSecs / 60)}m`;
  chartHost.replaceChildren(
    node("h3", `延迟趋势 · ${bLabel}`),
    buildLineChart({
      labels,
      range: netRange,
      interval: Math.max(bSecs, netQuality?.sample_interval_secs ?? 900),
      unit: "ms",
      series: [
        { name: "电信", values: bucketLookup("telecom"), lineClass: "probe-line-ct", dotClass: "probe-legend-ct" },
        { name: "联通", values: bucketLookup("unicom"), lineClass: "probe-line-cu", dotClass: "probe-legend-cu" },
        { name: "移动", values: bucketLookup("mobile"), lineClass: "probe-line-cm", dotClass: "probe-legend-cm" },
      ],
    }),
  );

  const latest = netQuality?.latest || [];
  const latestHead = node("div", undefined, "probe-panel-head");
  const latestTs = latest.find((s) => s.ts)?.ts;
  latestHead.append(
    node("h3", "最新观测点"),
    node("span", latestTs ? formatDateTime(latestTs) : "", "meta"),
  );
  const wrap = node("div", undefined, "probe-table-wrap");
  const table = node("table");
  table.innerHTML = "<thead><tr><th>运营商</th><th>地区</th><th>状态</th><th>中位</th><th>平均</th><th>P95</th><th>最低 / 最高</th><th>抖动</th><th>失败率</th><th>包数</th></tr></thead>";
  const tb = node("tbody");
  if (!latest.length) {
    const tr = node("tr");
    const td = node("td", "暂无启用的观测点");
    td.colSpan = 10;
    tr.append(td);
    tb.append(tr);
  }
  for (const s of latest) {
    const tr = node("tr");
    tr.append(
      node("td", carrierLabel(s.carrier)),
      node("td", regionLabel(s.region)),
    );
    if (s.status === "pending") {
      const pending = node("td", "等待采集", "meta");
      pending.colSpan = 8;
      tr.append(pending);
      tb.append(tr);
      continue;
    }
    const stTd = node("td");
    const badgeCls = s.status === "ok" ? "is-ok" : (s.status === "unsupported" || s.status === "refused" || s.status === "no_samples") ? "" : "is-bad";
    const badge = node("span", netStatusLabel(s.status), "probe-badge " + badgeCls);
    if (s.error) badge.title = s.error;
    stTd.append(badge);
    const measurable = s.status === "ok" || s.status === "timeout";
    const failVal = measurable ? (s.fail_rate_pct ?? s.loss_pct) : null;
    tr.append(
      stTd,
      node("td", formatMs(s.median_ms)),
      node("td", formatMs(s.avg_ms)),
      node("td", formatMs(s.p95_ms)),
      node("td", `${formatMs(s.min_ms)} / ${formatMs(s.max_ms)}`),
      node("td", formatMs(s.jitter_ms)),
      node("td", failVal != null ? failVal + "%" : "—"),
      node("td", `${s.received}/${s.sent}`),
    );
    tb.append(tr);
  }
  table.append(tb);
  wrap.append(table);
  latestHost.replaceChildren(latestHead, wrap);

  if (flash) {
    flashUpdated(peakHost);
    flashUpdated(latestHost);
  }
}

export function updateSpeedtestSection(detail, flash = false) {
  const host = document.getElementById("probe-speedtest-panel");
  if (!host) return;
  const stWrap = node("div", undefined, "probe-table-wrap");
  const stTable = node("table");
  stTable.innerHTML = "<thead><tr><th>时间</th><th>档位</th><th>状态</th><th>下载</th><th>上传</th><th>流量</th><th>耗时</th><th>备注</th></tr></thead>";
  const stTb = node("tbody");
  const runs = detail.speedtests || [];
  if (!runs.length) {
    const tr = node("tr");
    const td = node("td", "暂无测速记录");
    td.colSpan = 8;
    tr.append(td);
    stTb.append(tr);
  }
  for (const r of runs) {
    const tr = node("tr");
    const stMeta = speedtestStatusMeta(r.status);
    const stTd = node("td");
    stTd.append(node("span", stMeta.label, "probe-badge " + stMeta.cls));
    const active = (detail.tasks || []).find((t) => t.task_id === r.task_id && ["pending", "dispatched", "running"].includes(t.state));
    tr.append(
      node("td", formatDateTime(r.created_at)),
      node("td", speedtestPresetLabel(r.preset)),
      stTd,
      node("td", r.download_mbps != null ? r.download_mbps + " Mbps" : "—"),
      node("td", r.upload_mbps != null ? r.upload_mbps + " Mbps" : "—"),
      node("td", `↓ ${formatBytes(r.bytes_downloaded)} / ↑ ${formatBytes(r.bytes_uploaded)}`),
      node("td", (r.duration_ms / 1000).toFixed(1) + "s"),
      node("td", r.error || (active ? "进行中" : "—")),
    );
    stTb.append(tr);
  }
  stTable.append(stTb);
  stWrap.append(stTable);
  host.replaceChildren(node("h3", "测速记录"), stWrap);
  if (flash) flashUpdated(host);
}

export function updateActiveTasksSection(detail, onCancel) {
  const host = document.getElementById("probe-active-tasks");
  if (!host) return;
  const active = (detail.tasks || []).filter((t) => ["pending", "dispatched", "running"].includes(t.state));
  host.replaceChildren();
  if (!active.length) {
    host.hidden = true;
    return;
  }
  host.hidden = false;
  host.append(node("h3", "进行中任务"));
  for (const t of active) {
    const row = node("div", undefined, "probe-kv-item");
    const btn = node("button", "取消", "danger");
    btn.type = "button";
    btn.onclick = () => onCancel(t.task_id);
    row.append(
      node("span", `${formatTaskLabel(t.task)} · ${taskStateLabel(t.state)}`),
      btn,
    );
    host.append(row);
  }
}

function renderNetworkTab(body, detail, netQuality, netRange, loading, actions) {
  const top = node("div", undefined, "probe-panel");
  const head = node("div", undefined, "probe-panel-head");
  const titleBox = node("div", undefined, "probe-title-inline");
  titleBox.append(node("h3", "三网质量"));
  const infoDetails = node("details", undefined, "probe-hint-details");
  infoDetails.append(
    node("summary", "口径"),
    node("p", netQuality?.methodology || "由目标 VPS 主动向国内电信/联通/移动观测点发起 TCPing 探测；每轮仅统计有成功握手的测点，按实际请求数计算失败率。", "meta"),
  );
  titleBox.append(infoDetails);

  const btns = node("div", undefined, "probe-inline-actions");
  const runNet = node("button", "立即测三网");
  runNet.type = "button";
  runNet.dataset.probeAction = "net_quality";
  runNet.onclick = () => actions.triggerTask("net_quality");
  const speedBtn = node("button", "带宽测速");
  speedBtn.type = "button";
  speedBtn.dataset.probeAction = "speedtest";
  speedBtn.onclick = () => actions.openSpeedtest();
  const rangeHost = node("div");
  rangeHost.id = "probe-net-range";
  btns.append(runNet, speedBtn, rangeHost);
  head.append(titleBox, btns);

  const peakHost = node("div");
  peakHost.id = "probe-net-peak";
  const known = families(detail.server);
  peakHost.dataset.family = known.includes(detail.netFamily) ? detail.netFamily : known[0] ?? 4;
  if (known.length > 1) {
    const tabs = node("div", undefined, "probe-inline-actions");
    tabs.id = "probe-net-family";
    for (const v of known) {
      const tab = node("button", "IPv" + v, "probe-family");
      tab.type = "button";
      tab.dataset.family = v;
      tab.addEventListener("click", () => { detail.netFamily = v; });
      tabs.append(tab);
    }
    titleBox.append(tabs);
  }
  top.append(head, peakHost);
  body.append(top);

  const chartPanel = node("div", undefined, "probe-panel");
  chartPanel.id = "probe-net-chart";
  body.append(chartPanel);

  const detPanel = node("div", undefined, "probe-panel");
  detPanel.id = "probe-net-latest";
  body.append(detPanel);

  updateNetQualitySection(netQuality, netRange, loading, actions.onNetRange, false);

  const stPanel = node("div", undefined, "probe-panel");
  stPanel.id = "probe-speedtest-panel";
  body.append(stPanel);
  updateSpeedtestSection(detail, false);

  const activePanel = node("div", undefined, "probe-panel");
  activePanel.id = "probe-active-tasks";
  body.append(activePanel);
  updateActiveTasksSection(detail, actions.cancelTask);
}

function renderTrafficTab(body, detail) {
  const tr = detail.traffic;
  const cy = tr.cycle;
  const top = node("div", undefined, "probe-panel");
  const head = node("div", undefined, "probe-panel-head");
  const cycleText = `${trafficModeLabel(cy.mode)} · ${formatCycleRange(cy.cycle_start, cy.cycle_end)}`;
  const meta = node("span", cycleText, "meta");
  meta.title = `重置日每月 ${cy.reset_day} 日（${detail.time_zone}）；本机网卡统计与服务商账单可能存在误差`;
  head.append(node("h3", "流量与额度"), meta);

  const grid = node("div", undefined, "probe-stat-grid");
  grid.append(
    statBox("今日", formatBytes(tr.today.rx_bytes), `↑ ${formatBytes(tr.today.tx_bytes)}`, "主数值为入站，下方为出站"),
    statBox("昨日", formatBytes(tr.yesterday.rx_bytes), `↑ ${formatBytes(tr.yesterday.tx_bytes)}`, "主数值为入站，下方为出站"),
    statBox("本期已计", formatBytes(cy.billed_bytes), `↓ ${formatBytes(cy.rx_bytes)} · ↑ ${formatBytes(cy.tx_bytes)}`),
    statBox("剩余额度", cy.remaining_bytes != null ? formatBytes(cy.remaining_bytes) : "不限", cy.quota_bytes ? `共 ${formatBytes(cy.quota_bytes)}（${formatPct(cy.used_pct)}）` : ""),
    statBox("预计总量", formatBytes(cy.projected_bytes), `已过 ${cy.elapsed_days} / ${cy.total_days} 天`),
  );
  top.append(head, grid);
  body.append(top);

  const chartPanel = node("div", undefined, "probe-panel");
  chartPanel.append(node("h3", "近 30 天流量"), buildTrafficBarChart(tr.daily));
  body.append(chartPanel);

  const monthlyPanel = node("div", undefined, "probe-panel");
  monthlyPanel.append(node("h3", "月度汇总"));
  const wrap = node("div", undefined, "probe-table-wrap");
  const table = node("table");
  table.innerHTML = "<thead><tr><th>月份</th><th>入站</th><th>出站</th><th>合计</th></tr></thead>";
  const tb = node("tbody");
  if (!(tr.monthly || []).length) {
    const row = node("tr");
    const td = node("td", "暂无月度数据");
    td.colSpan = 4;
    row.append(td);
    tb.append(row);
  }
  for (const m of tr.monthly || []) {
    const row = node("tr");
    [m.month, formatBytes(m.rx_bytes), formatBytes(m.tx_bytes), formatBytes(m.rx_bytes + m.tx_bytes)]
      .forEach((v) => row.append(node("td", v)));
    tb.append(row);
  }
  table.append(tb);
  wrap.append(table);
  monthlyPanel.append(wrap);
  body.append(monthlyPanel);
}

function renderInfoTab(body, detail) {
  const s = detail.server;
  const si = detail.static_info;
  const b = s.billing || {};

  const sysPanel = node("div", undefined, "probe-panel");
  sysPanel.append(node("h3", "系统与硬件"));
  const kv = node("div", undefined, "probe-kv-grid");
  kv.append(
    kvItem("ID", s.id),
    kvItem("主机名", si?.hostname),
    kvItem("系统", si?.os_name),
    kvItem("内核", si?.kernel),
    kvItem("架构", si?.arch),
    kvItem("虚拟化", si?.virtualization),
    kvItem("CPU", si?.cpu_model),
    kvItem("核心", si?.cpu_cores),
    kvItem("内存", si ? formatBytes(si.mem_total_bytes) : null),
    kvItem("Swap", si ? formatBytes(si.swap_total_bytes) : null),
    kvItem("采集端", s.is_local ? "内置主控" : s.agent_version),
    kvItem("网卡", si?.primary_nics?.join(", ")),
    ...families(s).flatMap((v) => addressLines(s, v).map((line) => kvItem(...line))),
    kvItem("备注", s.notes),
  );
  sysPanel.append(kv);
  if (addressNote(s)) sysPanel.append(node("p", addressNote(s), "meta"));
  body.append(sysPanel);

  const bPanel = node("div", undefined, "probe-panel");
  bPanel.append(node("h3", "费用"));
  const bkv = node("div", undefined, "probe-kv-grid");
  bkv.append(
    kvItem("周期", cycleLabel(b.cycle)),
    kvItem("单价", b.price != null ? b.price + " " + b.currency : null),
    kvItem("到期日", b.expires_at),
  );
  bPanel.append(bkv);
  body.append(bPanel);
}
