import { node } from "/assets/shared/dom.js";
import { formatBytes, formatMs, formatPct, formatSpecBytes } from "./format.js";

export function renderCompareView(container, data, allServers, selectedIds, touched, onToggleServer) {
  container.replaceChildren();
  const panel = node("div", undefined, "probe-panel");
  panel.append(node("h2", "节点对比"));

  const picker = node("div", undefined, "probe-compare-picker");
  for (const s of allServers) {
    const lab = node("label", undefined, "probe-check");
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.checked = !touched || selectedIds.has(s.id);
    cb.addEventListener("change", () => onToggleServer(s.id, cb.checked));
    lab.append(cb, document.createTextNode(s.name));
    picker.append(lab);
  }
  panel.append(picker);

  const servers = data?.servers || [];
  if (!servers.length) {
    panel.append(node("p", "请选择要对比的服务器。", "meta"));
    container.append(panel);
    return;
  }

  const wrap = node("div", undefined, "probe-table-wrap");
  const table = node("table");
  const thead = node("thead");
  const hr = node("tr");
  hr.append(node("th", "指标"));
  for (const s of servers) {
    hr.append(node("th", `${s.region_code ? s.region_code + " · " : ""}${s.name}`));
  }
  thead.append(hr);
  table.append(thead);

  const tb = node("tbody");
  const addRow = (label, fn, title = "") => {
    const tr = node("tr");
    const th = node("td", label);
    if (title) th.title = title;
    tr.append(th);
    for (const s of servers) tr.append(node("td", fn(s)));
    tb.append(tr);
  };

  addRow("状态", (s) => s.online ? "在线" : "离线");
  addRow("规格", (s) => `${s.specs?.cpu_cores || "—"}核 / ${formatSpecBytes(s.specs?.mem_total_bytes)} / ${formatSpecBytes(s.specs?.disk_total_bytes)}`);
  addRow("CPU / 内存 / 盘", (s) => `${formatPct(s.metrics?.cpu_pct)} / ${formatPct(s.metrics?.mem_used_pct)} / ${formatPct(s.metrics?.disk_used_pct)}`);
  addRow("电信 / 失败率", (s) => `${formatMs(s.net?.telecom_ms)} / ${s.net?.telecom_loss != null ? s.net.telecom_loss + "%" : "—"}`, "最新轮中位延迟 / 24h TCP 失败率");
  addRow("联通 / 失败率", (s) => `${formatMs(s.net?.unicom_ms)} / ${s.net?.unicom_loss != null ? s.net.unicom_loss + "%" : "—"}`, "最新轮中位延迟 / 24h TCP 失败率");
  addRow("移动 / 失败率", (s) => `${formatMs(s.net?.mobile_ms)} / ${s.net?.mobile_loss != null ? s.net.mobile_loss + "%" : "—"}`, "最新轮中位延迟 / 24h TCP 失败率");
  addRow("剩余流量", (s) => s.traffic?.remaining_bytes != null ? `${formatBytes(s.traffic.remaining_bytes)} (${formatPct(s.traffic.used_pct)})` : "—");
  addRow("IP 风险分", (s) => {
    const ok = (s.ip_risks || []).filter((r) => r.status === "ok" && r.score != null);
    if (!ok.length) return "—";
    return ok.map((r) => `${r.source}:v${r.ip_version}=${r.score}`).join(", ");
  }, "各库原始评分，不合并");
  addRow("关键服务", (s) => {
    const picks = [["chatgpt", "GPT"], ["claude", "Claude"], ["netflix", "NF"], ["youtube", "YT"]];
    const found = picks.map(([id, short]) => {
      const m = (s.services || []).find((x) => x.service_id === id && x.ip_version === 4)
        || (s.services || []).find((x) => x.service_id === id);
      if (!m) return null;
      return `${short}:${m.status === "available" ? (m.region || "✓") : m.status === "partial" ? "部分" : m.status === "region_blocked" ? "✗" : "?"}`;
    }).filter(Boolean);
    return found.length ? found.join(" · ") : "—";
  });

  table.append(tb);
  wrap.append(table);
  panel.append(wrap);
  container.append(panel);
}
