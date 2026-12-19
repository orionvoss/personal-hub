import { node } from "/assets/shared/dom.js";
import { cycleLabel, formatBytes, formatMs, formatPct, formatSpecBytes } from "./format.js";

export function renderCompareView(container, data, allServers, selectedIds, touched, onToggleServer) {
  container.replaceChildren();
  const panel = node("div", undefined, "probe-panel");
  panel.append(node("h2", "多服务器横向比较"));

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
    panel.append(node("p", "请至少选择一台服务器进行比较。", "meta"));
    container.append(panel);
    return;
  }

  const wrap = node("div", undefined, "probe-table-wrap");
  const table = node("table");
  const thead = node("thead");
  const hr = node("tr");
  hr.append(node("th", "指标"));
  for (const s of servers) {
    hr.append(node("th", `${s.region_code ? "[" + s.region_code + "] " : ""}${s.name}`));
  }
  thead.append(hr);
  table.append(thead);

  const tb = node("tbody");
  const addRow = (label, fn) => {
    const tr = node("tr");
    tr.append(node("td", label));
    for (const s of servers) tr.append(node("td", fn(s)));
    tb.append(tr);
  };

  addRow("连接状态", (s) => s.online ? "在线" : "未连接");
  addRow("服务商", (s) => s.provider || "—");
  addRow("硬件规格", (s) => `${s.specs?.cpu_cores || "—"}核 / ${formatSpecBytes(s.specs?.mem_total_bytes)} / ${formatSpecBytes(s.specs?.disk_total_bytes)}`);
  addRow("CPU / 内存 / 硬盘", (s) => `${formatPct(s.metrics?.cpu_pct)} / ${formatPct(s.metrics?.mem_used_pct)} / ${formatPct(s.metrics?.disk_used_pct)}`);
  addRow("电信中位 / 24h TCP失败率", (s) => `${formatMs(s.net?.telecom_ms)} / ${s.net?.telecom_loss != null ? s.net.telecom_loss + "%" : "—"}`);
  addRow("联通中位 / 24h TCP失败率", (s) => `${formatMs(s.net?.unicom_ms)} / ${s.net?.unicom_loss != null ? s.net.unicom_loss + "%" : "—"}`);
  addRow("移动中位 / 24h TCP失败率", (s) => `${formatMs(s.net?.mobile_ms)} / ${s.net?.mobile_loss != null ? s.net.mobile_loss + "%" : "—"}`);
  addRow("剩余流量", (s) => s.traffic?.remaining_bytes != null ? `${formatBytes(s.traffic.remaining_bytes)} (${formatPct(s.traffic.used_pct)})` : "未设额度");
  addRow("IP 风险原始评分", (s) => {
    const ok = (s.ip_risks || []).filter((r) => r.status === "ok" && r.score != null);
    if (!ok.length) return "—";
    return ok.map((r) => `${r.source}:v${r.ip_version}=${r.score}`).join(", ");
  });
  addRow("AI/流媒体关键服务", (s) => {
    const picks = ["chatgpt", "claude", "netflix", "youtube"];
    const found = picks.map((id) => {
      const m = (s.services || []).find((x) => x.service_id === id && x.ip_version === 4)
        || (s.services || []).find((x) => x.service_id === id);
      if (!m) return null;
      return `${id}:${m.status === "available" ? (m.region || "✓") : m.status === "partial" ? "部分" : m.status === "region_blocked" ? "✗" : "?"}`;
    }).filter(Boolean);
    return found.length ? found.join(" · ") : "—";
  });
  addRow("续费价格 / 周期", (s) => s.billing?.renewal_price ? `${s.billing.renewal_price} ${s.billing.currency} / ${cycleLabel(s.billing.cycle)}` : "—");
  addRow("到期剩余天数", (s) => s.billing?.remaining_days != null ? s.billing.remaining_days + " 天" : "—");

  table.append(tb);
  wrap.append(table);
  panel.append(wrap);
  container.append(panel);
}
