import { node } from "/assets/shared/dom.js";
import { cycleLabel } from "./format.js";

export function renderBillingView(container, data, onEditServer) {
  container.replaceChildren();
  const sum = data.summary || { total_servers: 0, priced_servers: 0, by_currency: [], by_provider: [], by_region: [] };

  const top = node("div", undefined, "probe-panel");
  top.append(
    node("h2", "服务器费用总览"),
    node("p", data.disclaimer || "费用数据仅用于展示与统计，不自动续费，不自动生成记账流水。", "probe-disclaimer"),
  );

  const grid = node("div", undefined, "probe-stat-grid");
  const countBox = node("div", undefined, "probe-stat-box");
  countBox.append(
    node("div", "持有服务器数量", "probe-stat-label"),
    node("div", String(sum.total_servers), "probe-stat-value"),
    node("div", `已录入费用 ${sum.priced_servers} 台`, "meta"),
  );
  grid.append(countBox);

  for (const c of sum.by_currency) {
    const b = node("div", undefined, "probe-stat-box");
    b.append(
      node("div", `${c.currency} 币种汇总（${c.server_count} 台）`, "probe-stat-label"),
      node("div", `月均 ${c.monthly_renewal} ${c.currency}`, "probe-stat-value"),
      node("div", `年续费 ${c.annual_renewal} · 首期月均 ${c.monthly_purchase}`, "meta"),
    );
    grid.append(b);
  }
  top.append(grid);
  container.append(top);

  // Provider & Region rollups
  const roll = node("div", undefined, "probe-panel");
  roll.append(node("h3", "按服务商与地区汇总（多币种独立统计）"));
  const rWrap = node("div", undefined, "probe-table-wrap");
  const rTable = node("table");
  rTable.innerHTML = "<thead><tr><th>维度</th><th>名称</th><th>币种</th><th>数量</th><th>折算月均续费</th><th>预计年度续费</th></tr></thead>";
  const rTb = node("tbody");
  for (const item of sum.by_provider) {
    const tr = node("tr");
    ["服务商", item.key, item.currency, String(item.server_count), item.monthly_renewal, item.annual_renewal]
      .forEach((v) => tr.append(node("td", v)));
    rTb.append(tr);
  }
  for (const item of sum.by_region) {
    const tr = node("tr");
    ["地区", item.key, item.currency, String(item.server_count), item.monthly_renewal, item.annual_renewal]
      .forEach((v) => tr.append(node("td", v)));
    rTb.append(tr);
  }
  if (!sum.by_provider.length && !sum.by_region.length) {
    const tr = node("tr");
    const td = node("td", "尚未录入任何服务器费用记录");
    td.colSpan = 6;
    tr.append(td);
    rTb.append(tr);
  }
  rTable.append(rTb);
  rWrap.append(rTable);
  roll.append(rWrap);
  container.append(roll);

  // Full server billing table
  const listPanel = node("div", undefined, "probe-panel");
  listPanel.append(node("h3", "服务器费用明细"));
  const wrap = node("div", undefined, "probe-table-wrap");
  const table = node("table");
  table.innerHTML = "<thead><tr><th>服务器</th><th>服务商</th><th>地区</th><th>套餐</th><th>购买价</th><th>续费价</th><th>周期</th><th>到期日</th><th>剩余天数</th><th>自动续费</th><th>操作</th></tr></thead>";
  const tb = node("tbody");
  for (const s of data.servers || []) {
    const tr = node("tr");
    [
      s.name,
      s.provider || "—",
      s.region_label || s.region_code || "—",
      s.plan_name || "—",
      s.purchase_price ? `${s.purchase_price} ${s.currency}` : "—",
      s.renewal_price ? `${s.renewal_price} ${s.currency}` : "—",
      cycleLabel(s.cycle),
      s.expires_at || "—",
      s.remaining_days != null ? s.remaining_days + " 天" : "—",
      s.auto_renew ? "是" : "否",
    ].forEach((v) => tr.append(node("td", v)));
    const actTd = node("td");
    const editBtn = node("button", "编辑");
    editBtn.type = "button";
    editBtn.onclick = () => onEditServer(s.id);
    actTd.append(editBtn);
    tr.append(actTd);
    tb.append(tr);
  }
  table.append(tb);
  wrap.append(table);
  listPanel.append(wrap);
  container.append(listPanel);
}
