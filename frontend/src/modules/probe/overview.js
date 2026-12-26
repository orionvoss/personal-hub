import { node } from "./dom.js";
import {
  barToneClass,
  formatMs,
  formatPct,
  formatDateTime,
  formatRelativeTime,
  formatBytes,
  netStatusLabel,
  formatSpecBytes,
  formatSpeed,
  formatShortTime,
  formatUptime,
  latencyToneClass,
} from "./format.js";

function makeMeter(label, pct, value = formatPct(pct)) {
  const row = node("div", undefined, "probe-meter-row");
  const lab = node("span", label, "probe-meter-label");
  const track = node("progress", undefined, "probe-bar-track " + barToneClass(pct));
  track.setAttribute("aria-label", label);
  track.max = 100;
  track.value = Number.isFinite(pct) ? Math.max(0, Math.min(100, pct)) : 0;
  track.setAttribute("aria-valuetext", value);
  const val = node(
    "span",
    value,
    "probe-meter-val" + (Number.isFinite(pct) ? "" : " is-missing"),
  );
  row.append(lab, val, track);
  return row;
}

function makeCarrierCell(name, key, history, tip) {
  const cell = node("div", undefined, "probe-carrier-cell");
  const strip = node("div", undefined, "probe-strip");
  const last = history.length - 1;
  let index = last;
  const value = (sample) => {
    if (!sample) return "—";
    if (Number.isFinite(sample.ms)) return formatMs(sample.ms);
    const status = sample.statuses.includes("timeout") ? "timeout" : sample.statuses[0];
    return ({ timeout: "超时", refused: "拒绝", unsupported: "不支持", no_samples: "无" })[status] || "异常";
  };
  for (const round of history) {
    const s = round[key];
    const tone = s?.statuses.includes("timeout") && s.ms == null ? "is-timeout" : latencyToneClass(s?.ms);
    strip.append(node("span", "", tone));
  }
  strip.tabIndex = 0;
  strip.setAttribute("role", "slider");
  strip.setAttribute("aria-label", name + " 延迟历史");
  strip.setAttribute("aria-valuemin", "1");
  strip.setAttribute("aria-valuemax", String(history.length));
  function select(i, show = true) {
    index = Math.max(0, Math.min(last, i));
    const round = history[index];
    const s = round[key];
    const statusText = s ? s.statuses.map(netStatusLabel).join("/") : "无数据";
    const failText = s?.fail_pct != null ? `失败率 ${s.fail_pct}%` : statusText;
    const coverage = s?.targets ? ` · ${s.valid_targets}/${s.targets} 测点` : "";
    const label = `${formatShortTime(round.ts, "7d")} · ${name} ${value(s)} · ${failText}${coverage}`;
    strip.setAttribute("aria-valuenow", String(index + 1));
    strip.setAttribute("aria-valuetext", label);
    if (!show) return;
    strip.parentElement.parentElement.querySelector(".selected")?.classList.remove("selected");
    strip.children[index].classList.add("selected");
    tip.textContent = label;
    tip.hidden = false;
  }
  select(last, false);
  const pick = (e) => {
    const left = strip.firstElementChild.getBoundingClientRect().left - 1;
    const width = strip.getBoundingClientRect().right - left;
    select(Math.floor((e.clientX - left) * history.length / width));
  };
  const hide = () => {
    tip.hidden = true;
    strip.children[index].classList.remove("selected");
  };
  strip.onpointermove = pick;
  strip.onpointerdown = pick;
  strip.onpointerleave = (e) => { if (e.pointerType === "mouse") hide(); };
  strip.onblur = hide;
  strip.onfocus = () => select(index);
  strip.onkeydown = (e) => {
    const next = { ArrowLeft: index - 1, ArrowRight: index + 1, Home: 0, End: last }[e.key];
    if (next != null) { e.preventDefault(); select(next); }
    if (e.key === "Escape") hide();
  };
  cell.append(node("span", name), strip, node("strong", value(history[last][key])));
  return cell;
}

export function renderOverview(data, state, onOpenServer) {
  const counts = data.counts || { total: 0, online: 0, offline: 0 };
  document.getElementById("count-total").textContent = String(counts.total);
  document.getElementById("count-online").textContent = String(counts.online);
  document.getElementById("count-offline").textContent = String(counts.offline);

  for (const pill of document.querySelectorAll("[data-status-filter]")) {
    pill.setAttribute("aria-pressed", String(pill.dataset.statusFilter === state.statusFilter));
    pill.classList.toggle("is-active", pill.dataset.statusFilter === state.statusFilter);
  }

  const all = data.servers || [];
  let list = [...all];
  if (state.statusFilter === "online") list = list.filter((s) => s.online);
  if (state.statusFilter === "offline") list = list.filter((s) => !s.online);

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
      list.sort((a, b) => cmpNum(a.latest_disk?.disk_used_pct ?? a.metrics?.disk_used_pct, b.latest_disk?.disk_used_pct ?? b.metrics?.disk_used_pct));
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
  note.textContent = list.length === all.length
    ? `${all.length} 台服务器`
    : `显示 ${list.length} / ${all.length} 台`;

  const grid = document.getElementById("probe-cards");
  const empty = document.getElementById("probe-empty");
  grid.replaceChildren();
  empty.hidden = list.length > 0;
  document.getElementById("probe-history-key").hidden = !list.some((s) => s.net_history?.length);
  if (!list.length) {
    empty.querySelector("h2").textContent = all.length ? "没有符合筛选的服务器" : "暂无服务器";
    empty.querySelector("p").textContent = all.length ? "切换到全部查看其他节点。" : "点击「添加服务器」接入远程节点。";
    return;
  }

  for (const s of list) {
    const card = node("article", undefined, "probe-card" + (s.online ? "" : " is-offline"));
    card.addEventListener("click", (e) => {
      if (!e.target.closest(".probe-carriers")) onOpenServer(s.id);
    });

    const head = node("div", undefined, "probe-card-head");
    const ident = node("div", undefined, "probe-card-identity");
    const badgeText = s.region_code || s.region_label || (s.is_local ? "HUB" : "VPS");
    const title = node("button", s.name, "probe-card-name");
    title.type = "button";
    title.title = s.name;
    title.setAttribute("aria-label", "查看 " + s.name);
    ident.append(node("span", badgeText, "probe-region-badge"), title);
    const chip = node(
      "span",
      undefined,
      "probe-status-chip " + (s.online ? "is-online" : "is-offline"),
    );
    chip.append(
      node("span", undefined, "probe-status-dot"),
      document.createTextNode(s.revoked ? "已撤销" : s.online ? "在线" : s.registered || s.is_local ? "离线" : "待接入"),
    );
    head.append(ident, chip);

    const specParts = [];
    if (s.specs?.cpu_cores) specParts.push(s.specs.cpu_cores + " 核");
    if (s.specs?.mem_total_bytes) specParts.push(formatSpecBytes(s.specs.mem_total_bytes));
    if (s.specs?.disk_total_bytes) specParts.push(formatSpecBytes(s.specs.disk_total_bytes) + " 盘");
    const specLine = node("div", specParts.length ? specParts.join(" · ") : "等待上报", "probe-spec-line");

    const meters = node("div", undefined, "probe-meters");
    meters.append(
      makeMeter("CPU", s.metrics?.cpu_pct),
      makeMeter("内存", s.metrics?.mem_used_pct),
      makeMeter("磁盘", s.latest_disk?.disk_used_pct ?? s.metrics?.disk_used_pct),
      s.metrics?.swap_total_bytes === 0 ? makeMeter("Swap", null, "未启用")
        : makeMeter("Swap", s.metrics?.swap_used_pct),
    );

    const carriers = node("div", undefined, "probe-carriers");
    const history = s.net_history || [];
    if (history.length) {
      const tip = node("div", "", "probe-round-tip");
      tip.hidden = true;
      carriers.append(
        makeCarrierCell("电信", "telecom", history, tip),
        makeCarrierCell("联通", "unicom", history, tip),
        makeCarrierCell("移动", "mobile", history, tip),
        tip,
      );
    } else {
      carriers.append(node("span", "暂无三网数据", "meta"));
    }
    card.append(head, specLine, meters, carriers);
    if (s.traffic?.quota_bytes) {
      card.append(makeMeter(
        "流量",
        s.traffic.used_pct,
        formatBytes(s.traffic.billed_bytes) + " / " + formatBytes(s.traffic.quota_bytes),
      ));
    }

    const speeds = node("div", undefined, "probe-card-speeds");
    const up = s.rates ? formatSpeed(s.rates.tx_bps) : "—";
    const down = s.rates ? formatSpeed(s.rates.rx_bps) : "—";
    speeds.append(node("span", "↑ " + up), node("span", "↓ " + down));
    speeds.title = "最近周期平均速率";

    const foot = node("div", undefined, "probe-card-foot");
    const seen = node("span", formatRelativeTime(s.last_seen_at, data.server_time));
    if (s.last_seen_at) seen.title = "最近联系：" + formatDateTime(s.last_seen_at);
    foot.append(node("span", s.metrics ? formatUptime(s.metrics.uptime_secs) : "—"), seen);

    card.append(speeds, foot);
    grid.append(card);
  }
}
