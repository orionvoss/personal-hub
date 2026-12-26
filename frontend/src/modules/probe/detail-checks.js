import { node } from "./dom.js";
import {
  formatDateTime,
  formatShortTime,
  serviceStatusMeta,
} from "./format.js";

export function kvItem(k, v) {
  const row = node("div", undefined, "probe-kv-item");
  row.append(node("span", k), node("span", v === null || v === undefined || v === "" ? "—" : String(v)));
  return row;
}

export function flashUpdated(el) {
  if (!el) return;
  el.classList.remove("probe-updated");
  void el.offsetWidth;
  el.classList.add("probe-updated");
}

export function families(s) {
  return [4, 6].filter((v) => s["ipv" + v + "_error"] !== "not_configured"
    && (s["ipv" + v] || (v === 6 && (s.local_ipv6?.length || s.ipv6_source))));
}

export function addressLines(s, v) {
  const ip = s["ipv" + v];
  const error = s["ipv" + v + "_error"];
  const lines = [];
  if (ip) lines.push([(error ? "上次 IPv" : "公网 IPv") + v, ip]);
  if (v === 6 && s.local_ipv6?.length) lines.push(["本机 IPv6", s.local_ipv6.join("\n")]);
  if (v === 6 && s.ipv6_source) lines.push(["选路源地址", s.ipv6_source]);
  if (error) lines.push(["IPv" + v + " 异常", error]);
  return lines;
}

export function addressNote(s) {
  const known = families(s);
  const reasons = [4, 6].filter((v) => !known.includes(v))
    .map((v) => s["ipv" + v + "_error"]).filter((e) => e && e !== "not_configured");
  if (reasons.length) return `出口待确认（${reasons.join("、")}）`;
  return known.length ? "" : "等待公网地址上报";
}

function serviceLine(row, entry) {
  const meta = entry ? serviceStatusMeta(entry.status) : { label: "待测", cls: "" };
  row.className = "probe-service-line " + meta.cls;
  const label = meta.label + (entry?.region ? " · " + entry.region : "");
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
      serviceLine(row, entry);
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

export function renderServicesTab(body, detail, actions) {
  const known = families(detail.server);
  const version = known.includes(detail.family) ? detail.family : known[0];
  detail.family = version;
  const top = node("section", undefined, "probe-panel");
  const tools = node("div", undefined, "probe-panel-head");
  const tabs = node("div", undefined, "probe-inline-actions");
  if (known.length > 1) {
    for (const v of known) {
      const tab = node("button", "IPv" + v, "probe-family");
      tab.type = "button";
      tab.dataset.probeAction = "family";
      tab.setAttribute("aria-pressed", String(v === version));
      tab.onclick = () => {
        if (version === v) return;
        detail.family = v;
        const pending = body.querySelector("#probe-task-progress");
        body.replaceChildren();
        renderServicesTab(body, detail, actions);
        if (pending) body.append(pending);
        body.querySelector('[aria-pressed="true"]').focus();
      };
      tabs.append(tab);
    }
  } else tabs.append(node("h3", "网络属性"));
  const buttons = node("div", undefined, "probe-inline-actions");
  const check = node("button", "查询公网 IP");
  check.type = "button";
  check.dataset.probeAction = "public_ip";
  check.onclick = () => actions.triggerTask("public_ip");
  buttons.append(check);
  if (version && detail.server["ipv" + version] && !detail.server["ipv" + version + "_error"]) {
    const refresh = node("button", "刷新属性");
    refresh.type = "button";
    refresh.dataset.probeAction = "ip_quality";
    refresh.onclick = () => actions.triggerTask("ip_quality", { ip_version: version });
    buttons.append(refresh);
  }
  tools.append(tabs, buttons);
  const host = node("div", undefined, "probe-ip-addrs");
  host.id = "probe-ip-content";
  top.append(tools, host);
  body.append(top);
  updateIpSection(detail);
  if (!version) return;
  const head = node("div", undefined, "probe-panel-head");
  head.append(node("h3", "服务检测"));
  body.append(head);
  const all = node("button", "全部重测");
  all.type = "button";
  all.dataset.probeAction = "service_all";
  all.onclick = () => actions.triggerTask("service_check", { ip_version: version });
  head.append(all);
  const grid = node("div", undefined, "probe-services");
  for (const def of detail.service_catalog) {
    if (!def["supports_ipv" + version]) continue;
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
    retry.onclick = () => actions.triggerTask("service_check", {
      ip_version: version, service_id: def.id, service_label: def.label,
    });
    const row = node("span");
    row.dataset.family = version;
    serviceLine(row, null);
    summary.append(row);
    const desc = node("p");
    desc.dataset.note = version;
    info.append(desc);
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
  const s = detail.server, v = detail.family;
  host.replaceChildren();
  if (!v) {
    host.append(node("span", addressNote(s), "meta"));
    return;
  }
  const lines = addressLines(s, v);
  const rows = detail.ip_quality.current.filter((r) => r.ip_version === v && r.ip === s["ipv" + v]);
  const fields = {};
  for (const row of rows) {
    if (row.status !== "ok") continue;
    for (const [key, value] of Object.entries(row.payload)) {
      if (value != null && value !== "") fields[key] ??= value;
    }
  }
  const place = [...new Set([fields.country, fields.region, fields.city].filter(Boolean))];
  if (place.length) lines.push(["位置", place.join(" · ")]);
  if (fields.asn) lines.push(["ASN", "AS" + fields.asn]);
  if (fields.org) lines.push(["运营组织", fields.org]);
  if (fields.ptr && fields.ptr !== s["ipv" + v]) lines.push(["PTR", fields.ptr]);
  if (fields.is_bogon === true) lines.push(["地址类型", "保留或未分配"]);
  for (const [key, value] of lines) {
    const item = kvItem(key, value);
    if (key === "PTR" || (v === 6 && value.includes(":"))) {
      const text = item.lastElementChild;
      text.replaceChildren();
      for (const part of value.split(/(?<=[.:])(?!:)/)) {
        if (text.hasChildNodes()) text.append(document.createElement("wbr"));
        text.append(part);
      }
    }
    host.append(item);
  }
  if (rows.length && !rows.some((r) => r.status === "ok"))
    host.append(node("span", rows.some((r) => r.status === "quota_exceeded") ? "属性查询受限" : "属性查询失败", "meta"));
  const history = detail.ip_quality.history?.filter((entry) => entry.ip_version === v && entry.ip !== s["ipv" + v]);
  if (history?.length) {
    const list = node("details");
    list.append(node("summary", "历史地址"));
    for (const entry of history) list.append(kvItem(formatDateTime(entry.last_seen), entry.ip));
    host.append(list);
  }
  if (flash) flashUpdated(host);
}
