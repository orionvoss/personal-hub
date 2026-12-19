import { node } from "/assets/shared/dom.js";
import { buildLineChart, buildTrafficBarChart } from "./charts.js";
import {
  carrierLabel,
  cycleLabel,
  formatBytes,
  formatDateTime,
  formatMs,
  formatPct,
  formatSpeed,
  formatShortTime,
  formatUptime,
  ipStatusMeta,
  netStatusLabel,
  regionLabel,
  serviceStatusMeta,
  trafficModeLabel,
} from "./format.js";

function statBox(label, value, sub = "") {
  const b = node("div", undefined, "probe-stat-box");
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
  for (const [val, label] of [["24h", "24 小时"], ["7d", "7 天"], ["30d", "30 天"]]) {
    const btn = node("button", label, current === val ? "is-active" : "");
    btn.type = "button";
    btn.onclick = () => onSelect(val);
    wrap.append(btn);
  }
  return wrap;
}

export function renderDetailLoading(body, serverLabel) {
  body.replaceChildren();
  const panel = node("div", undefined, "probe-panel probe-state-panel");
  panel.setAttribute("role", "status");
  panel.setAttribute("aria-live", "polite");
  panel.append(
    node("h3", `正在加载「${serverLabel}」的服务器详情…`),
    node("p", "数据就绪前已禁用编辑、撤销凭据、移除及手动检测等操作。", "meta"),
  );
  body.append(panel);
}

export function renderDetailError(body, { serverLabel, onRetry, onBack }) {
  body.replaceChildren();
  const panel = node("div", undefined, "probe-panel probe-state-panel is-error");
  panel.setAttribute("role", "alert");
  panel.append(
    node("h3", `无法加载「${serverLabel}」的详情`),
    node("p", "可重试或切换服务器。详情加载成功后才能操作该服务器。", "meta"),
  );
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
  netQuality,
  activeTab,
  metricsRange,
  netRange,
  actions,
}) {
  const s = detail.server;
  document.getElementById("detail-name").textContent = s.name;
  const si = detail.static_info;
  const subParts = [
    s.revoked ? "已撤销" : s.online ? "在线" : s.registered || s.is_local ? "未连接" : "待接入",
    si ? si.os_name : "等待上报系统信息",
    s.agent_version ? "Agent v" + s.agent_version : "",
    s.last_seen_at ? "最近联系 " + formatDateTime(s.last_seen_at) : "从未上报",
  ].filter(Boolean);
  document.getElementById("detail-subtitle").textContent = subParts.join(" · ");

  const body = document.getElementById("detail-body");
  body.replaceChildren();

  if (activeTab === "summary") renderSummaryTab(body, detail, metricsSeries, metricsRange, actions);
  else if (activeTab === "network") renderNetworkTab(body, detail, netQuality, netRange, actions);
  else if (activeTab === "traffic") renderTrafficTab(body, detail);
  else if (activeTab === "services") renderServicesTab(body, detail, actions);
  else if (activeTab === "ip") renderIpTab(body, detail, actions);
  else if (activeTab === "info") renderInfoTab(body, detail, actions);
  if (activeTab !== "network") renderPending(detail);
}

export function renderPending(detail) {
  document.getElementById("probe-task-progress")?.remove();
  const body = document.getElementById("detail-body");
  const pending = detail.tasks?.filter(t => ["pending", "running", "dispatched"].includes(t.state)) || [];
  if (pending.length) {
    const labels = { service_check: "服务检查", public_ip: "公网地址", collect_metrics: "资源采集", net_quality: "三网", speedtest: "带宽测速" };
    const progress = node("p", "待完成任务 · " + pending.map(t => labels[t.task.type] || "检测").join("、"), "meta");
    progress.id = "probe-task-progress";
    body.append(progress);
  }
}

function renderSummaryTab(body, detail, metricsSeries, metricsRange, actions) {
  const m = detail.latest_metrics;
  const r = detail.latest_rates;
  const d = detail.latest_disk;
  const diskPct = d?.disk_used_pct ?? m?.disk_used_pct ?? null;
  const diskTotal = d?.disk_total_bytes ?? m?.disk_total_bytes ?? null;
  const diskAvail = m?.disk_avail_bytes ?? d?.disk_avail_bytes ?? null;
  const diskMounts = d?.disks?.length ? d.disks : (m?.disks || []);
  const top = node("div", undefined, "probe-panel");
  const head = node("div", undefined, "probe-panel-head");
  head.append(node("h3", "当前资源状态"));
  const collectBtn = node("button", "立即采集一次");
  collectBtn.type = "button";
  collectBtn.onclick = () => actions.triggerTask("collect_metrics");
  head.append(collectBtn);

  const grid = node("div", undefined, "probe-stat-grid");
  grid.append(
    statBox("CPU 占用", m ? formatPct(m.cpu_pct) : "—", m ? `Steal ${formatPct(m.cpu_steal_pct)} · 负载 ${m.load1}/${m.load5}/${m.load15}` : ""),
    statBox("内存占用", m ? formatPct(m.mem_used_pct) : "—", m ? `${formatBytes(m.mem_used_bytes)} / ${formatBytes(m.mem_total_bytes)} (已剔除可回收缓存)` : ""),
    statBox("Swap 占用", m?.swap_total_bytes === 0 ? "未启用" : formatPct(m?.swap_used_pct), m ? `${formatBytes(m.swap_used_bytes)} / ${formatBytes(m.swap_total_bytes)}` : ""),
    statBox("磁盘占用", diskPct != null ? formatPct(diskPct) : "—", diskTotal ? `剩余 ${formatBytes(diskAvail)} / ${formatBytes(diskTotal)}` : ""),
    statBox("周期平均上行", r ? formatSpeed(r.tx_bps) : "—", r ? `采样间隔 ${r.interval_secs} 秒` : ""),
    statBox("周期平均下行", r ? formatSpeed(r.rx_bps) : "—", m ? formatUptime(m.uptime_secs) : ""),
  );
  top.append(head, grid);
  body.append(top);

  // Trend chart
  const chartPanel = node("div", undefined, "probe-panel");
  const cHead = node("div", undefined, "probe-panel-head");
  cHead.append(
    node("h3", `资源趋势（粒度：${metricsSeries?.resolution || "—"}）`),
    rangeButtons(metricsRange, actions.onMetricsRange),
  );
  const pts = metricsSeries?.points || [];
  chartPanel.append(
    cHead,
    buildLineChart({
      labels: pts.map((p) => p.ts),
      range: metricsRange,
      unit: "%",
      maxY: 100,
      series: [
        { name: "CPU", values: pts.map((p) => p.cpu_pct), lineClass: "probe-line-cpu", dotClass: "probe-legend-cpu" },
        { name: "内存", values: pts.map((p) => p.mem_used_pct), lineClass: "probe-line-mem", dotClass: "probe-legend-mem" },
        { name: "硬盘", values: pts.map((p) => p.disk_used_pct), lineClass: "probe-line-disk", dotClass: "probe-legend-disk" },
      ],
    }),
  );
  body.append(chartPanel);

  // Quick disk mounts & recent tasks
  if (diskMounts.length) {
    const dp = node("div", undefined, "probe-panel");
    dp.append(node("h3", "磁盘挂载明细"));
    const wrap = node("div", undefined, "probe-table-wrap");
    const table = node("table");
    table.innerHTML = "<thead><tr><th>挂载点</th><th>设备</th><th>类型</th><th>已用</th><th>可用</th><th>总量</th><th>使用率</th></tr></thead>";
    const tb = node("tbody");
    for (const dm of diskMounts) {
      const tr = node("tr");
      [dm.mount, dm.device, dm.fs_type, formatBytes(dm.used_bytes), formatBytes(dm.avail_bytes), formatBytes(dm.total_bytes), formatPct(dm.usage_pct)]
        .forEach((v) => tr.append(node("td", v)));
      tb.append(tr);
    }
    table.append(tb);
    wrap.append(table);
    dp.append(wrap);
    body.append(dp);
  }
}

function renderNetworkTab(body, detail, netQuality, netRange, actions) {
  const top = node("div", undefined, "probe-panel");
  const head = node("div", undefined, "probe-panel-head");
  head.append(node("h3", "三网网络质量（电信 / 联通 / 移动）"));
  const btns = node("div", undefined, "probe-inline-actions");
  const runNet = node("button", "手动测一轮三网");
  runNet.type = "button";
  runNet.onclick = () => actions.triggerTask("net_quality");
  const speedBtn = node("button", "手动带宽测速…");
  speedBtn.type = "button";
  speedBtn.onclick = () => actions.openSpeedtest();
  btns.append(runNet, speedBtn, rangeButtons(netRange, actions.onNetRange));
  head.append(btns);
  top.append(
    head,
    node("p", netQuality?.methodology || "测量方向：由目标 VPS 主动向国内观测点发起（非国内节点单向回测）。方法：非 root TCPing；失败率不等同于 ICMP 丢包率。", "probe-disclaimer"),
  );

  // Peak vs off-peak comparison (sample-weighted over measurable ok/timeout probes across full range)
  const peakRows = netQuality?.peak_comparison || [];
  const pWrap = node("div", undefined, "probe-table-wrap");
  const pTable = node("table");
  pTable.innerHTML = "<thead><tr><th>运营商</th><th>晚高峰中位 (20:00-24:00)</th><th>晚高峰 TCP 失败率</th><th>非高峰中位</th><th>非高峰 TCP 失败率</th><th>可测样本 (高/非高)</th></tr></thead>";
  const ptb = node("tbody");
  for (const row of peakRows) {
    const tr = node("tr");
    const pkFail = row.peak_fail_rate_pct ?? row.peak_loss_pct;
    const offFail = row.offpeak_fail_rate_pct ?? row.offpeak_loss_pct;
    const unm = (row.peak_unmeasurable_samples || 0) + (row.offpeak_unmeasurable_samples || 0);
    [
      carrierLabel(row.carrier),
      formatMs(row.peak_median_ms),
      pkFail != null ? pkFail + "%" : "—",
      formatMs(row.offpeak_median_ms),
      offFail != null ? offFail + "%" : "—",
      `${row.peak_samples} / ${row.offpeak_samples}` + (unm ? ` (排除不可测 ${unm})` : ""),
    ].forEach((t) => tr.append(node("td", t)));
    ptb.append(tr);
  }
  pTable.append(ptb);
  pWrap.append(pTable);
  top.append(pWrap);
  body.append(top);

  // Pre-aggregated time-bucketed trend chart (covers full 24h / 7d / 30d window including latest bucket)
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
  const bLabel = bSecs >= 3600 ? `${bSecs / 3600} 小时` : `${Math.round(bSecs / 60)} 分钟`;

  const chartPanel = node("div", undefined, "probe-panel");
  chartPanel.append(
    node("h3", `延迟中位数趋势（全范围分桶粒度：${bLabel}）`),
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
  body.append(chartPanel);

  // Detailed latest targets
  const detPanel = node("div", undefined, "probe-panel");
  detPanel.append(node("h3", "各地区观测点明细（最近一轮，VPS → 国内）"));
  const wrap = node("div", undefined, "probe-table-wrap");
  const table = node("table");
  table.innerHTML = "<thead><tr><th>运营商</th><th>地区</th><th>栈</th><th>方法</th><th>状态</th><th>中位</th><th>平均</th><th>P95</th><th>最低/最高</th><th>抖动</th><th>TCP 失败率</th><th>包数</th><th>测量时间</th></tr></thead>";
  const tb = node("tbody");
  const latest = netQuality?.latest || [];
  if (!latest.length) {
    const tr = node("tr");
    const td = node("td", "尚无三网测量记录");
    td.colSpan = 13;
    tr.append(td);
    tb.append(tr);
  }
  for (const s of latest) {
    const tr = node("tr");
    tr.append(
      node("td", carrierLabel(s.carrier)),
      node("td", regionLabel(s.region)),
      node("td", "IPv" + s.ip_version),
      node("td", (s.method || "tcping").toUpperCase()),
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
      node("td", formatDateTime(s.ts)),
    );
    tb.append(tr);
  }
  table.append(tb);
  wrap.append(table);
  detPanel.append(wrap);
  body.append(detPanel);

  // Manual speedtest history
  const stPanel = node("div", undefined, "probe-panel");
  stPanel.append(node("h3", "手动带宽测速记录"));
  const stWrap = node("div", undefined, "probe-table-wrap");
  const stTable = node("table");
  stTable.innerHTML = "<thead><tr><th>时间</th><th>档位</th><th>状态</th><th>下载</th><th>上传</th><th>流量消耗</th><th>耗时</th><th>备注</th></tr></thead>";
  const stTb = node("tbody");
  const runs = detail.speedtests || [];
  if (!runs.length) {
    const tr = node("tr");
    const td = node("td", "暂无手动测速记录（系统绝不会自动执行测速）");
    td.colSpan = 8;
    tr.append(td);
    stTb.append(tr);
  }
  for (const r of runs) {
    const tr = node("tr");
    const cancelBtn = (detail.tasks || []).find((t) => t.task_id === r.task_id && ["pending", "dispatched", "running"].includes(t.state));
    tr.append(
      node("td", formatDateTime(r.created_at)),
      node("td", r.preset),
      node("td", r.status),
      node("td", r.download_mbps != null ? r.download_mbps + " Mbps" : "—"),
      node("td", r.upload_mbps != null ? r.upload_mbps + " Mbps" : "—"),
      node("td", `↓ ${formatBytes(r.bytes_downloaded)} / ↑ ${formatBytes(r.bytes_uploaded)}`),
      node("td", (r.duration_ms / 1000).toFixed(1) + "s"),
      node("td", r.error || (cancelBtn ? "进行中" : "—")),
    );
    stTb.append(tr);
  }
  stTable.append(stTb);
  stWrap.append(stTable);
  stPanel.append(stWrap);
  body.append(stPanel);

  // Active cancellable tasks
  const active = (detail.tasks || []).filter((t) => ["pending", "dispatched", "running"].includes(t.state));
  if (active.length) {
    const tp = node("div", undefined, "probe-panel");
    tp.append(node("h3", "进行中 / 待下发任务"));
    for (const t of active) {
      const row = node("div", undefined, "probe-kv-item");
      const btn = node("button", "取消任务", "danger");
      btn.type = "button";
      btn.onclick = () => actions.cancelTask(t.task_id);
      row.append(node("span", `${t.task?.type || "task"} (${t.state}) · ${t.task_id}`), btn);
      tp.append(row);
    }
    body.append(tp);
  }
}

function renderTrafficTab(body, detail) {
  const tr = detail.traffic;
  const cy = tr.cycle;
  const top = node("div", undefined, "probe-panel");
  top.append(
    node("h3", "流量统计与额度"),
    node("p", `统计口径：${trafficModeLabel(cy.mode)} · 账期 ${cy.cycle_start} 至 ${cy.cycle_end}（重置日每月 ${cy.reset_day} 日，时区 ${detail.time_zone}）。本地网卡统计与服务商账单可能存在误差。`, "probe-disclaimer"),
  );
  const grid = node("div", undefined, "probe-stat-grid");
  grid.append(
    statBox("今日入站 / 出站", `${formatBytes(tr.today.rx_bytes)}`, `↑ ${formatBytes(tr.today.tx_bytes)}`),
    statBox("昨日入站 / 出站", `${formatBytes(tr.yesterday.rx_bytes)}`, `↑ ${formatBytes(tr.yesterday.tx_bytes)}`),
    statBox("本周期已计费", formatBytes(cy.billed_bytes), `入站 ${formatBytes(cy.rx_bytes)} · 出站 ${formatBytes(cy.tx_bytes)}`),
    statBox("本周期剩余额度", cy.remaining_bytes != null ? formatBytes(cy.remaining_bytes) : "未设额度", cy.quota_bytes ? `总额度 ${formatBytes(cy.quota_bytes)} (${formatPct(cy.used_pct)})` : "在编辑服务器中配置"),
    statBox("预计本周期总量", formatBytes(cy.projected_bytes), `已过 ${cy.elapsed_days} / ${cy.total_days} 天`),
  );
  top.append(grid);
  body.append(top);

  const chartPanel = node("div", undefined, "probe-panel");
  chartPanel.append(node("h3", "最近 30 天每日流量"), buildTrafficBarChart(tr.daily));
  body.append(chartPanel);

  const monthlyPanel = node("div", undefined, "probe-panel");
  monthlyPanel.append(node("h3", "历史月份汇总"));
  const wrap = node("div", undefined, "probe-table-wrap");
  const table = node("table");
  table.innerHTML = "<thead><tr><th>月份</th><th>入站 (下载)</th><th>出站 (上传)</th><th>双向合计</th></tr></thead>";
  const tb = node("tbody");
  if (!(tr.monthly || []).length) {
    const row = node("tr");
    const td = node("td", "暂无历史月份统计");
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
  if (ip) lines.push([(error ? "上次成功的公网 " : "公网 ") + "IPv" + v, ip]);
  if (v === 6 && s.local_ipv6?.length) lines.push(["本机全局 IPv6", s.local_ipv6.join("\n")]);
  if (v === 6 && s.ipv6_source) lines.push(["IPv6 选路源地址", s.ipv6_source]);
  if (error) lines.push(["IPv" + v + " 出口待确认", error]);
  return lines;
}

function addressNote(s) {
  const known = families(s);
  const reasons = [4, 6].filter(v => !known.includes(v))
    .map(v => s["ipv" + v + "_error"]).filter(e => e && e !== "not_configured");
  if (reasons.length) return "出口待确认（" + reasons.join("、") + "），可在 IP 质量页重查。";
  return known.length ? "" : "等待公网地址上报，可在 IP 质量页重查。";
}

function serviceLine(row, entry, v, dual) {
  const meta = entry ? serviceStatusMeta(entry.status) : { label: "待检测", cls: "" };
  row.className = "probe-service-line " + meta.cls;
  const label = (dual ? "IPv" + v + " " : "") + meta.label + (entry?.region ? " · " + entry.region : "");
  const time = node("time", formatShortTime(entry?.checked_at, "24h"));
  time.title = formatDateTime(entry?.checked_at);
  row.replaceChildren(node("span", label), time);
}

// Reuse the card, buttons and disclosure node so that focus and expanded state survive.
export function updateServiceRows(entries) {
  for (const card of document.querySelectorAll(".probe-service")) {
    const rows = card.querySelectorAll("[data-family]");
    for (const row of rows) {
      const v = Number(row.dataset.family);
      const entry = entries.find(c => c.service_id === card.dataset.service && c.ip_version === v);
      if (!entry) continue;
      serviceLine(row, entry, v, rows.length > 1);
      card.querySelector("[data-note='" + v + "']").textContent =
        "IPv" + v + " · " + formatDateTime(entry.checked_at) + (entry.detail ? " · " + entry.detail : "");
    }
  }
}

function renderServicesTab(body, detail, actions) {
  const available = families(detail.server);
  const head = node("div", undefined, "probe-panel-head");
  head.append(node("h3", "服务可用性"));
  body.append(head);
  const note = addressNote(detail.server);
  if (note) body.append(node("p", note, "meta"));
  for (const v of available) {
    if (detail.server["ipv" + v + "_error"]) {
      body.append(node("p", "IPv" + v + " 出口待确认 · " + detail.server["ipv" + v + "_error"], "meta"));
    }
  }
  if (!available.length) return;
  function run(versions, id) {
    const options = {};
    if (id) options.service_id = id;
    if (versions.length === 1) options.ip_version = versions[0];
    actions.triggerTask("service_check", options);
  }
  const all = node("button", "重测全部服务");
  all.onclick = () => run(available);
  head.append(all);
  const grid = node("div", undefined, "probe-services");
  for (const def of detail.service_catalog) {
    const versions = available.filter(v => def["supports_ipv" + v]);
    if (!versions.length) continue;
    const card = node("article", undefined, "probe-service");
    card.dataset.service = def.id;
    const info = node("details");
    const summary = node("summary", def.label);
    summary.title = "展开检测说明";
    info.append(summary);
    const retry = node("button", "↻", "probe-retest");
    retry.setAttribute("aria-label", "重测 " + def.label);
    retry.onclick = () => run(versions, def.id);
    for (const v of versions) {
      const row = node("span");
      row.dataset.family = v;
      serviceLine(row, null, v, versions.length > 1);
      summary.append(row);
      const desc = node("p");
      desc.dataset.note = v;
      info.append(desc);
      if (versions.length > 1) {
        const single = node("button", "仅测 IPv" + v);
        single.setAttribute("aria-label", "重测 " + def.label + " IPv" + v);
        single.onclick = () => run([v], def.id);
        info.append(single);
      }
    }
    info.append(node("p", def.note, "meta"));
    card.append(info, retry);
    grid.append(card);
  }
  body.append(grid);
  updateServiceRows(detail.service_checks);
  body.append(node("p", "地区仅来自平台响应。展开服务名称查看检测日期、说明与错误。", "meta"));
}

function renderIpTab(body, detail, actions) {
  const s = detail.server;
  const top = node("div", undefined, "probe-panel");
  const head = node("div", undefined, "probe-panel-head");
  head.append(node("h3", "IP 属性与风险信誉"));
  const btns = node("div", undefined, "probe-inline-actions");
  const checkIpBtn = node("button", "重查公网 IP");
  checkIpBtn.type = "button";
  checkIpBtn.onclick = () => actions.triggerTask("public_ip");
  const refreshBtn = node("button", "重新查询 IP 质量");
  refreshBtn.type = "button";
  refreshBtn.onclick = () => actions.refreshIpQuality();
  const available = families(s);
  btns.append(checkIpBtn);
  if (available.some(v => s["ipv" + v] && !s["ipv" + v + "_error"])) btns.append(refreshBtn);
  head.append(btns);
  top.append(
    head,
    node("p", "不同数据库评分模型含义不同，本面板严格保留各库原始分数与风险因子，不做缺乏依据的平均合并。第三方 API Key 仅保存在主服务器，不下发给远程 Agent。", "probe-disclaimer"),
  );

  const cur = detail.ip_quality?.current || [];
  const providers = new Map((detail.ip_quality?.providers || []).map((p) => [p.id, p]));

  if (addressNote(s)) top.append(node("p", addressNote(s), "meta"));
  for (const fam of available) {
    const ipStr = s["ipv" + fam];
    const famPanel = node("div", undefined, "probe-panel");
    for (const line of addressLines(s, fam)) famPanel.append(kvItem(...line));
    top.append(famPanel);
    if (!ipStr || s["ipv" + fam + "_error"]) continue;
    const rows = cur.filter(r => r.ip_version === fam && r.ip === ipStr);

    // Detect cross-database risk disagreement
    const riskLevels = new Set(rows.filter((r) => r.kind === "risk" && r.status === "ok" && r.risk_level).map((r) => r.risk_level));
    if (riskLevels.size > 1) {
      famPanel.append(node("p", `多数据库判断存在差异：${[...riskLevels].join(" / ")}`, "probe-disclaimer probe-diff-warn"));
    }

    const wrap = node("div", undefined, "probe-table-wrap");
    const table = node("table");
    table.innerHTML = "<thead><tr><th>数据源</th><th>状态</th><th>原始评分</th><th>风险等级</th><th>归属 / ASN</th><th>属性标记</th><th>时间 / 说明</th></tr></thead>";
    const tb = node("tbody");
    if (!rows.length) {
      const tr = node("tr");
      const td = node("td", ipStr ? "等待主服务器调度查询（或点击“重新查询 IP 质量”）" : `此服务器未检测到 IPv${fam} 地址`);
      td.colSpan = 7;
      tr.append(td);
      tb.append(tr);
    }
    for (const r of rows) {
      const pDef = providers.get(r.source);
      const stMeta = ipStatusMeta(r.status);
      const pay = r.payload || {};
      const locParts = [pay.country_code || pay.country, pay.region, pay.city].filter(Boolean).join(" / ");
      const asnPart = [pay.asn ? "AS" + String(pay.asn).replace(/^AS/i, "") : "", pay.as_name || pay.org || pay.isp || pay.ptr].filter(Boolean).join(" ");
      const flags = [];
      if (pay.is_datacenter === true) flags.push("机房");
      if (pay.is_residential === true) flags.push("住宅");
      if (pay.is_proxy === true) flags.push("代理");
      if (pay.is_vpn === true) flags.push("VPN");
      if (pay.is_tor === true) flags.push("Tor");
      if (pay.is_abuser === true) flags.push("滥用记录");
      if (pay.is_mobile === true) flags.push("移动");

      const tr = node("tr");
      tr.append(node("td", pDef ? pDef.label : r.source === "ptr_dns" ? "PTR 反向解析" : r.source));
      const stTd = node("td");
      stTd.append(node("span", stMeta.label, "probe-badge " + stMeta.cls));
      tr.append(
        stTd,
        node("td", r.score != null ? `${r.score}${r.score_scale ? " (" + r.score_scale + ")" : ""}` : "—"),
        node("td", r.risk_level || "—"),
        node("td", [locParts, asnPart].filter(Boolean).join(" · ") || "—"),
        node("td", flags.length ? flags.join(" / ") : "—"),
        node("td", r.error || formatDateTime(r.checked_at)),
      );
      tb.append(tr);
    }
    table.append(tb);
    wrap.append(table);
    famPanel.append(wrap);
  }

  // IP history
  const hist = (detail.ip_quality?.history || []).filter(h => available.includes(h.ip_version));
  if (hist.length) {
    const hp = node("div", undefined, "probe-panel");
    hp.append(node("h3", "历史公网 IP 变更记录"));
    const wrap = node("div", undefined, "probe-table-wrap");
    const table = node("table");
    table.innerHTML = "<thead><tr><th>栈</th><th>IP 地址</th><th>首次观测</th><th>最近观测</th></tr></thead>";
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
    top.append(hp);
  }

  body.append(top);
}

function renderInfoTab(body, detail) {
  const s = detail.server;
  const si = detail.static_info;
  const b = s.billing || {};

  const sysPanel = node("div", undefined, "probe-panel");
  sysPanel.append(node("h3", "系统与硬件静态信息"));
  const kv = node("div", undefined, "probe-kv-grid");
  kv.append(
    kvItem("服务器 ID", s.id),
    kvItem("主机名", si?.hostname),
    kvItem("操作系统", si?.os_name),
    kvItem("内核版本", si?.kernel),
    kvItem("架构", si?.arch),
    kvItem("虚拟化", si?.virtualization),
    kvItem("CPU 型号", si?.cpu_model),
    kvItem("逻辑核心数", si?.cpu_cores),
    kvItem("总内存", si ? formatBytes(si.mem_total_bytes) : null),
    kvItem("Swap 总量", si ? formatBytes(si.swap_total_bytes) : null),
    kvItem("Agent 版本", s.is_local ? "内置主控采集" : s.agent_version),
    kvItem("主要网卡", si?.primary_nics?.join(", ")),
    ...families(s).flatMap(v => addressLines(s, v).map(line => kvItem(...line))),
    kvItem("备注", s.notes),
  );
  sysPanel.append(kv);
  if (addressNote(s)) sysPanel.append(node("p", addressNote(s), "meta"));
  body.append(sysPanel);

  const bPanel = node("div", undefined, "probe-panel");
  bPanel.append(node("h3", "付款记录"));
  const bkv = node("div", undefined, "probe-kv-grid");
  bkv.append(
    kvItem("付款周期", cycleLabel(b.cycle)),
    kvItem("单价", b.price != null ? b.price + " " + b.currency : null),
    kvItem("到期日", b.expires_at),
  );
  bPanel.append(bkv);
  body.append(bPanel);
}
