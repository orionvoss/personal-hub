import { node } from "/assets/shared/dom.js";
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
  formatShortTime,
  formatTaskLabel,
  formatUptime,
  ipStatusMeta,
  netStatusLabel,
  regionLabel,
  riskLevelMeta,
  serviceStatusMeta,
  speedtestPresetLabel,
  speedtestStatusMeta,
  taskStateLabel,
  trafficModeLabel,
} from "./format.js";

function statBox(label, value, sub = "", title = "") {
  const b = node("div", undefined, "probe-stat-box");
  if (title) b.title = title;
  b.append(node("div", label, "probe-stat-label"), node("div", value, "probe-stat-value"));
  if (sub) b.append(node("div", sub, "meta"));
  return b;
}

function kvItem(k, v) {
  const row = node("div", undefined, "probe-kv-item");
  row.append(node("span", k), node("span", v === null || v === undefined || v === "" ? "—" : String(v)));
  return row;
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

function flashUpdated(el) {
  if (!el) return;
  el.classList.remove("probe-updated");
  void el.offsetWidth;
  el.classList.add("probe-updated");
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
  body.replaceChildren();

  if (activeTab === "summary") {
    renderSummaryTab(body, detail, metricsSeries, metricsRange, metricsLoading, actions);
  } else if (activeTab === "network") {
    renderNetworkTab(body, detail, netQuality, netRange, netLoading, actions);
  } else if (activeTab === "traffic") {
    renderTrafficTab(body, detail);
  } else if (activeTab === "services") {
    renderServicesTab(body, detail, actions);
  } else if (activeTab === "ip") {
    renderIpTab(body, detail, actions);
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
    ? (m.cpu_steal_pct > 0 ? `Steal ${formatPct(m.cpu_steal_pct)} · ` : "") + `负载 ${m.load1}/${m.load5}/${m.load15}`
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
  const latestTs = latest[0]?.ts;
  latestHead.append(
    node("h3", "最新观测点"),
    node("span", latestTs ? formatDateTime(latestTs) : "", "meta"),
  );
  const wrap = node("div", undefined, "probe-table-wrap");
  const table = node("table");
  table.innerHTML = "<thead><tr><th>运营商</th><th>地区</th><th>协议</th><th>状态</th><th>中位</th><th>平均</th><th>P95</th><th>最低 / 最高</th><th>抖动</th><th>失败率</th><th>包数</th></tr></thead>";
  const tb = node("tbody");
  if (!latest.length) {
    const tr = node("tr");
    const td = node("td", "暂无三网数据");
    td.colSpan = 11;
    tr.append(td);
    tb.append(tr);
  }
  for (const s of latest) {
    const tr = node("tr");
    tr.append(
      node("td", carrierLabel(s.carrier)),
      node("td", regionLabel(s.region)),
      node("td", "IPv" + s.ip_version),
    );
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
    node("p", netQuality?.methodology || "由目标 VPS 主动向国内电信/联通/移动观测点发起 TCPing 探测；失败率为有效包 TCP 握手失败占比（不等同于 ICMP 丢包），拒绝连接与不支持样本不计入均值。", "meta"),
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

function families(s) {
  return [4, 6].filter((v) => s["ipv" + v + "_error"] !== "not_configured"
    && (s["ipv" + v] || (v === 6 && (s.local_ipv6?.length || s.ipv6_source))));
}

function addressLines(s, v) {
  const ip = s["ipv" + v];
  const error = s["ipv" + v + "_error"];
  const lines = [];
  if (ip) lines.push([(error ? "上次 IPv" : "公网 IPv") + v, ip]);
  if (v === 6 && s.local_ipv6?.length) lines.push(["本机 IPv6", s.local_ipv6.join("\n")]);
  if (v === 6 && s.ipv6_source) lines.push(["选路源地址", s.ipv6_source]);
  if (error) lines.push(["IPv" + v + " 异常", error]);
  return lines;
}

function addressNote(s) {
  const known = families(s);
  const reasons = [4, 6].filter((v) => !known.includes(v))
    .map((v) => s["ipv" + v + "_error"]).filter((e) => e && e !== "not_configured");
  if (reasons.length) return `出口待确认（${reasons.join("、")}）`;
  return known.length ? "" : "等待公网地址上报";
}

function serviceLine(row, entry, v, dual) {
  const meta = entry ? serviceStatusMeta(entry.status) : { label: "待测", cls: "" };
  row.className = "probe-service-line " + meta.cls;
  const label = (dual ? "v" + v + " " : "") + meta.label + (entry?.region ? " · " + entry.region : "");
  const time = node("time", formatShortTime(entry?.checked_at, "24h"));
  time.title = formatDateTime(entry?.checked_at);
  row.replaceChildren(node("span", label), time);
}

// Reuse the card, buttons and disclosure node so that focus and expanded state survive.
export function updateServiceRows(entries) {
  for (const card of document.querySelectorAll(".probe-service")) {
    const rows = card.querySelectorAll("[data-family]");
    let hit = false;
    for (const row of rows) {
      const v = Number(row.dataset.family);
      const entry = entries.find((c) => c.service_id === card.dataset.service && c.ip_version === v);
      if (!entry) continue;
      hit = true;
      serviceLine(row, entry, v, rows.length > 1);
      card.querySelector("[data-note='" + v + "']").textContent =
        "IPv" + v + " · " + formatDateTime(entry.checked_at) + (entry.detail ? " · " + entry.detail : "");
    }
    if (hit) flashUpdated(card);
  }
}

export function setServiceBusy(serviceId, busy) {
  const cards = serviceId
    ? document.querySelectorAll(`.probe-service[data-service="${serviceId}"]`)
    : document.querySelectorAll(".probe-service");
  for (const card of cards) {
    card.classList.toggle("is-checking", !!busy);
  }
}

function renderServicesTab(body, detail, actions) {
  const available = families(detail.server);
  const head = node("div", undefined, "probe-panel-head");
  head.append(node("h3", "服务检测"));
  body.append(head);
  const note = addressNote(detail.server);
  if (note) body.append(node("p", note, "meta"));
  for (const v of available) {
    if (detail.server["ipv" + v + "_error"]) {
      body.append(node("p", `IPv${v} 异常 · ${detail.server["ipv" + v + "_error"]}`, "meta"));
    }
  }
  if (!available.length) return;
  function run(versions, id, label) {
    const options = {};
    if (id) options.service_id = id;
    if (versions.length === 1) options.ip_version = versions[0];
    if (label) options.service_label = label;
    actions.triggerTask("service_check", options);
  }
  const all = node("button", "全部重测");
  all.type = "button";
  all.dataset.probeAction = "service_all";
  all.onclick = () => run(available, null, "");
  head.append(all);
  const grid = node("div", undefined, "probe-services");
  for (const def of detail.service_catalog) {
    const versions = available.filter((v) => def["supports_ipv" + v]);
    if (!versions.length) continue;
    const card = node("article", undefined, "probe-service");
    card.dataset.service = def.id;
    const info = node("details");
    const summary = node("summary", def.label);
    summary.title = "展开详情";
    info.append(summary);
    const retry = node("button", "↻", "probe-retest");
    retry.type = "button";
    retry.dataset.probeAction = "service_item";
    retry.setAttribute("aria-label", "重测 " + def.label);
    retry.onclick = () => run(versions, def.id, def.label);
    for (const v of versions) {
      const row = node("span");
      row.dataset.family = v;
      serviceLine(row, null, v, versions.length > 1);
      summary.append(row);
      const desc = node("p");
      desc.dataset.note = v;
      info.append(desc);
      if (versions.length > 1) {
        const single = node("button", "仅测 v" + v);
        single.type = "button";
        single.dataset.probeAction = "service_item";
        single.setAttribute("aria-label", "重测 " + def.label + " IPv" + v);
        single.onclick = () => run([v], def.id, def.label);
        info.append(single);
      }
    }
    info.append(node("p", def.note, "meta"));
    card.append(info, retry);
    grid.append(card);
  }
  body.append(grid);
  updateServiceRows(detail.service_checks);
}

export function updateIpSection(detail, flash = false) {
  const host = document.getElementById("probe-ip-content");
  if (!host) return;
  const s = detail.server;
  const available = families(s);
  const refreshBtn = document.querySelector("[data-probe-action='ip_quality']");
  if (refreshBtn) {
    refreshBtn.hidden = !available.some((v) => s["ipv" + v] && !s["ipv" + v + "_error"]);
  }

  host.replaceChildren();
  const note = addressNote(s);
  if (note) host.append(node("p", note, "meta"));

  const cur = detail.ip_quality?.current || [];
  const providers = new Map((detail.ip_quality?.providers || []).map((p) => [p.id, p]));

  for (const fam of available) {
    const ipStr = s["ipv" + fam];
    const famPanel = node("div", undefined, "probe-ip-family");
    const addrBox = node("div", undefined, "probe-ip-addrs");
    for (const line of addressLines(s, fam)) addrBox.append(kvItem(...line));
    famPanel.append(addrBox);

    if (ipStr && !s["ipv" + fam + "_error"]) {
      const rows = cur.filter((r) => r.ip_version === fam && r.ip === ipStr);
      const riskLevels = new Set(rows.filter((r) => r.kind === "risk" && r.status === "ok" && r.risk_level).map((r) => riskLevelMeta(r.risk_level).label));
      if (riskLevels.size > 1) {
        famPanel.append(node("p", `各库风险评估存在差异：${[...riskLevels].join(" / ")}`, "probe-disclaimer probe-diff-warn"));
      }

      const wrap = node("div", undefined, "probe-table-wrap");
      const table = node("table");
      table.innerHTML = "<thead><tr><th>数据源</th><th>状态</th><th>原始分</th><th>风险</th><th>归属 / ASN</th><th>标记</th><th>时间</th></tr></thead>";
      const tb = node("tbody");
      if (!rows.length) {
        const tr = node("tr");
        const td = node("td", "暂无查询结果");
        td.colSpan = 7;
        tr.append(td);
        tb.append(tr);
      }
      for (const r of rows) {
        const pDef = providers.get(r.source);
        const stMeta = ipStatusMeta(r.status);
        const riskMeta = riskLevelMeta(r.risk_level);
        const pay = r.payload || {};
        const locParts = [pay.country_code || pay.country, pay.region, pay.city].filter(Boolean).join(" / ");
        const asnPart = [pay.asn ? "AS" + String(pay.asn).replace(/^AS/i, "") : "", pay.as_name || pay.org || pay.isp || pay.ptr].filter(Boolean).join(" ");
        const flags = [];
        if (pay.is_datacenter === true) flags.push("机房");
        if (pay.is_residential === true) flags.push("住宅");
        if (pay.is_proxy === true) flags.push("代理");
        if (pay.is_vpn === true) flags.push("VPN");
        if (pay.is_tor === true) flags.push("Tor");
        if (pay.is_abuser === true) flags.push("滥用");
        if (pay.is_mobile === true) flags.push("移动");

        const tr = node("tr");
        tr.append(node("td", pDef ? pDef.label : r.source === "ptr_dns" ? "PTR" : r.source));
        const stTd = node("td");
        const stBadge = node("span", stMeta.label, "probe-badge " + stMeta.cls);
        if (r.error) stBadge.title = r.error;
        stTd.append(stBadge);
        const scoreTd = node("td", r.score != null ? String(r.score) : "—");
        if (r.score != null && r.score_scale) scoreTd.title = r.score_scale;
        const riskTd = node("td");
        if (r.risk_level) riskTd.append(node("span", riskMeta.label, "probe-badge " + riskMeta.cls));
        else riskTd.textContent = "—";
        const timeTd = node("td", r.error ? r.error : formatRelativeTime(r.checked_at, detail.server_time));
        if (!r.error && r.checked_at) timeTd.title = formatDateTime(r.checked_at);

        tr.append(
          stTd,
          scoreTd,
          riskTd,
          node("td", [locParts, asnPart].filter(Boolean).join(" · ") || "—"),
          node("td", flags.length ? flags.join(" / ") : "—"),
          timeTd,
        );
        tb.append(tr);
      }
      table.append(tb);
      wrap.append(table);
      famPanel.append(wrap);
    }
    host.append(famPanel);
  }

  const hist = (detail.ip_quality?.history || []).filter((h) => available.includes(h.ip_version));
  if (hist.length) {
    const hp = node("div", undefined, "probe-ip-history");
    hp.append(node("h4", "变更记录"));
    const wrap = node("div", undefined, "probe-table-wrap");
    const table = node("table");
    table.innerHTML = "<thead><tr><th>协议</th><th>IP</th><th>首次</th><th>最近</th></tr></thead>";
    const tb = node("tbody");
    for (const h of hist) {
      const tr = node("tr");
      ["IPv" + h.ip_version, h.ip, formatDateTime(h.first_seen), formatDateTime(h.last_seen)]
        .forEach((v) => tr.append(node("td", v)));
      tb.append(tr);
    }
    table.append(tb);
    wrap.append(table);
    hp.append(wrap);
    host.append(hp);
  }
  if (flash) flashUpdated(host);
}

function renderIpTab(body, detail, actions) {
  const top = node("div", undefined, "probe-panel");
  const head = node("div", undefined, "probe-panel-head");
  head.append(node("h3", "IP 质量"));
  const btns = node("div", undefined, "probe-inline-actions");
  const checkIpBtn = node("button", "检测公网 IP");
  checkIpBtn.type = "button";
  checkIpBtn.dataset.probeAction = "public_ip";
  checkIpBtn.onclick = () => actions.triggerTask("public_ip");
  const refreshBtn = node("button", "刷新 IP 质量");
  refreshBtn.type = "button";
  refreshBtn.dataset.probeAction = "ip_quality";
  refreshBtn.onclick = () => actions.refreshIpQuality();
  btns.append(checkIpBtn, refreshBtn);
  head.append(btns);

  const host = node("div");
  host.id = "probe-ip-content";
  top.append(head, host);
  body.append(top);
  updateIpSection(detail, false);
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
