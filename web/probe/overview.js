import { node } from "/assets/shared/dom.js";
import {
  barToneClass,
  formatMs,
  formatPct,
  formatRelativeTime,
  formatSpecBytes,
  formatSpeed,
  formatUptime,
  latencyToneClass,
} from "./format.js";

function makeMeter(label, pct) {
  const row = node("div", undefined, "probe-meter-row");
  const lab = node("span", label, "probe-meter-label");
  const track = node("div", undefined, "probe-bar-track");
  const fill = node("div", undefined, "probe-bar-fill " + barToneClass(pct));
  const clamped = Number.isFinite(pct) ? Math.max(0, Math.min(100, pct)) : 0;
  fill.style.width = clamped + "%";
  track.append(fill);
  const val = node(
    "span",
    Number.isFinite(pct) ? formatPct(pct) : "—",
    "probe-meter-val" + (Number.isFinite(pct) ? "" : " is-missing"),
  );
  row.append(lab, track, val);
  return row;
}

function makeCarrierCell(name, ms) {
  const cell = node("div", undefined, "probe-carrier-cell");
  cell.append(
    node("span", name, "probe-carrier-name"),
    node("span", Number.isFinite(ms) ? formatMs(ms) : "—", "probe-carrier-val " + latencyToneClass(ms)),
  );
  return cell;
}

export function renderOverview(data, state, onOpenServer) {
  const counts = data.counts || { total: 0, online: 0, offline: 0 };
  document.getElementById("count-total").textContent = String(counts.total);
  document.getElementById("count-online").textContent = String(counts.online);
  document.getElementById("count-offline").textContent = String(counts.offline);

  const groupSelect = document.getElementById("probe-group-filter");
  const prevGroup = state.group;
  const groups = data.groups || [];
  groupSelect.replaceChildren(
    new Option("全部分组", ""),
    ...groups.map((g) => new Option(g, g)),
  );
  groupSelect.value = groups.includes(prevGroup) ? prevGroup : "";
  state.group = groupSelect.value;

  for (const pill of document.querySelectorAll("[data-status-filter]")) {
    pill.classList.toggle("is-active", pill.dataset.statusFilter === state.statusFilter);
  }

  let list = [...(data.servers || [])];
  if (state.statusFilter === "online") list = list.filter((s) => s.online);
  if (state.statusFilter === "offline") list = list.filter((s) => !s.online);
  if (state.group) list = list.filter((s) => s.group_name === state.group);

  const cmpNum = (a, b, asc = false) => {
    const va = Number.isFinite(a) ? a : (asc ? Infinity : -Infinity);
    const vb = Number.isFinite(b) ? b : (asc ? Infinity : -Infinity);
    return asc ? va - vb : vb - va;
  };
  switch (state.sort) {
    case "name":
      list.sort((a, b) => a.name.localeCompare(b.name, "zh-CN"));
      break;
    case "cpu":
      list.sort((a, b) => cmpNum(a.metrics?.cpu_pct, b.metrics?.cpu_pct));
      break;
    case "mem":
      list.sort((a, b) => cmpNum(a.metrics?.mem_used_pct, b.metrics?.mem_used_pct));
      break;
    case "disk":
      list.sort((a, b) => cmpNum(a.metrics?.disk_used_pct, b.metrics?.disk_used_pct));
      break;
    case "telecom":
      list.sort((a, b) => cmpNum(a.net_medians?.telecom, b.net_medians?.telecom, true));
      break;
    case "status":
      list.sort((a, b) => Number(b.online) - Number(a.online) || a.sort_order - b.sort_order);
      break;
    default:
      list.sort((a, b) => a.sort_order - b.sort_order || Number(b.is_local) - Number(a.is_local));
  }

  const note = document.getElementById("probe-overview-note");
  note.textContent = "显示 " + list.length + " / " + (data.servers || []).length + " 台 · VPS 主动 TCPing（最近一轮有效观测点加权中位数）";

  const grid = document.getElementById("probe-cards");
  const empty = document.getElementById("probe-empty");
  grid.replaceChildren();
  empty.hidden = list.length > 0;
  if (!list.length) return;

  for (const s of list) {
    const card = node("article", undefined, "probe-card" + (s.online ? "" : " is-offline"));
    card.tabIndex = 0;
    card.setAttribute("role", "button");
    card.setAttribute("aria-label", s.name + (s.online ? " 在线" : " 未连接") + "，点击查看详情");
    const open = () => onOpenServer(s.id);
    card.addEventListener("click", open);
    card.addEventListener("keydown", (event) => {
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        open();
      }
    });

    const head = node("div", undefined, "probe-card-head");
    const ident = node("div", undefined, "probe-card-identity");
    const badgeText = s.region_code || (s.is_local ? "HUB" : "VPS");
    ident.append(
      node("span", badgeText, "probe-region-badge"),
      node("span", s.name, "probe-card-name"),
    );
    const chip = node(
      "span",
      undefined,
      "probe-status-chip " + (s.online ? "is-online" : "is-offline"),
    );
    chip.append(
      node("span", undefined, "probe-status-dot"),
      document.createTextNode(s.revoked ? "已撤销" : s.online ? "在线" : s.registered || s.is_local ? "未连接" : "待接入"),
    );
    head.append(ident, chip);

    const specParts = [];
    if (s.specs?.cpu_cores) specParts.push(s.specs.cpu_cores + "核");
    if (s.specs?.mem_total_bytes) specParts.push(formatSpecBytes(s.specs.mem_total_bytes));
    if (s.specs?.disk_total_bytes) specParts.push(formatSpecBytes(s.specs.disk_total_bytes));
    const specLine = node("div", specParts.length ? specParts.join(" · ") : "等待上报硬件信息", "probe-spec-line");

    const meters = node("div", undefined, "probe-meters");
    meters.append(
      makeMeter("CPU", s.metrics?.cpu_pct),
      makeMeter("内存", s.metrics?.mem_used_pct),
      makeMeter("硬盘", s.metrics?.disk_used_pct),
    );
    if (s.traffic && s.traffic.quota_bytes) {
      meters.append(makeMeter("流量", s.traffic.used_pct));
    }

    const carriers = node("div", undefined, "probe-carriers");
    carriers.append(
      makeCarrierCell("电信", s.net_medians?.telecom),
      makeCarrierCell("联通", s.net_medians?.unicom),
      makeCarrierCell("移动", s.net_medians?.mobile),
    );

    const speeds = node("div", undefined, "probe-card-speeds");
    const up = s.rates ? formatSpeed(s.rates.tx_bps) : "—";
    const down = s.rates ? formatSpeed(s.rates.rx_bps) : "—";
    speeds.append(
      node("span", "↑ " + up),
      node("span", "↓ " + down),
    );
    speeds.title = "最近采样周期平均速率";

    const foot = node("div", undefined, "probe-card-foot");
    foot.append(
      node("span", s.metrics ? formatUptime(s.metrics.uptime_secs) : "—"),
      node("span", formatRelativeTime(s.last_seen_at, data.server_time)),
    );

    card.append(head, specLine, meters, carriers, speeds, foot);
    grid.append(card);
  }
}
