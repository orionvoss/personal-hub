import { node } from "/assets/shared/dom.js";
import {
  formatDateTime,
  formatRelativeTime,
  formatShortTime,
  ipStatusMeta,
  riskLevelMeta,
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

export function renderServicesTab(body, detail, actions) {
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

export function renderIpTab(body, detail, actions) {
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
