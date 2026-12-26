import { node } from "./dom.js";
import { formatBytes, formatMs, formatShortTime } from "./format.js";

const SVG_NS = "http://www.w3.org/2000/svg";

function svgEl(tag, attrs = {}) {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) {
    el.setAttribute(k, String(v));
  }
  return el;
}

/** Build an interactive multi-line SVG chart supporting hover & touch tooltips. */
export function buildLineChart({ series, labels, range, interval, unit = "", maxY = null, emptyText = "暂无足够采样数据" }) {
  const wrap = node("div", undefined, "probe-chart-wrap");
  if (!labels || !labels.length || !series.some((s) => s.values.some((v) => Number.isFinite(v)))) {
    wrap.append(node("p", emptyText, "meta"));
    return wrap;
  }

  const compact = window.matchMedia("(max-width: 600px)").matches;
  const width = compact ? 380 : 760;
  const height = 220;
  const padL = 56;
  const padR = 14;
  const padT = 16;
  const padB = 26;
  const innerW = width - padL - padR;
  const innerH = height - padT - padB;

  let peak = maxY ?? 0;
  if (maxY === null) {
    for (const s of series) {
      for (const v of s.values) {
        if (Number.isFinite(v) && v > peak) peak = v;
      }
    }
    peak = peak > 0 ? peak * 1.15 : 10;
  }

  const span = labels.at(-1) - labels[0];
  const xAt = (i) => padL + (span ? (labels[i] - labels[0]) / span : 0.5) * innerW;
  const yAt = (v) => padT + innerH - (Math.max(0, Math.min(peak, v)) / peak) * innerH;

  const svg = svgEl("svg", {
    viewBox: `0 0 ${width} ${height}`,
    class: "probe-chart-svg",
    role: "img",
    "aria-label": series.map((s) => s.name).join("、") + "趋势图",
  });

  // Grid lines & Y axis labels
  for (let i = 0; i <= 4; i++) {
    const val = (peak / 4) * i;
    const y = yAt(val);
    svg.append(svgEl("line", {
      x1: padL, y1: y, x2: width - padR, y2: y,
      stroke: "#2d3748", "stroke-width": 1, "stroke-dasharray": i === 0 ? "" : "3 3",
    }));
    const t = svgEl("text", {
      x: padL - 6, y: y + 4, "text-anchor": "end", fill: "#aab6cb", "font-size": 11,
    });
    t.textContent = (val >= 100 ? Math.round(val) : Math.round(val * 10) / 10) + unit;
    svg.append(t);
  }

  // X axis labels (4–5 ticks)
  const tickCount = Math.min(compact ? 3 : 5, labels.length);
  for (let i = 0; i < tickCount; i++) {
    const ratio = tickCount === 1 ? .5 : i / (tickCount - 1);
    const t = svgEl("text", {
      x: padL + ratio * innerW, y: height - 6, "text-anchor": i === 0 ? "start" : i === tickCount - 1 ? "end" : "middle",
      fill: "#aab6cb", "font-size": 11,
    });
    t.textContent = formatShortTime(labels[0] + ratio * span, range);
    svg.append(t);
  }

  // Allow collection jitter and bucket rounding, but never bridge two periods.
  const maxGap = interval * 1.5;
  // Lines (breaking segments on null/missing values — never fake continuity!)
  for (const s of series) {
    let d = "";
    let penDown = false;
    for (let i = 0; i < labels.length; i++) {
      const v = s.values[i];
      if (!Number.isFinite(v)) {
        penDown = false;
        continue;
      }
      if (labels[i] - labels[i - 1] > maxGap) penDown = false;
      if (!penDown && (!Number.isFinite(s.values[i + 1]) || labels[i + 1] - labels[i] > maxGap)) {
        svg.append(svgEl("circle", { cx: xAt(i), cy: yAt(v), r: 2, class: s.lineClass, fill: "none" }));
      }
      d += (penDown ? " L" : "M") + xAt(i).toFixed(1) + " " + yAt(v).toFixed(1);
      penDown = true;
    }
    if (d) {
      svg.append(svgEl("path", {
        d, fill: "none", class: s.lineClass, "stroke-width": 1.8, "stroke-linejoin": "round", "stroke-linecap": "round",
      }));
    }
  }

  const cursorLine = svgEl("line", {
    x1: 0, y1: padT, x2: 0, y2: height - padB,
    stroke: "#aab6cb", "stroke-width": 1, "stroke-dasharray": "2 2", opacity: 0,
  });
  svg.append(cursorLine);

  const tooltip = node("div", "", "probe-chart-tooltip");
  tooltip.hidden = true;

  function hideCursor() {
    cursorLine.setAttribute("opacity", "0");
    tooltip.hidden = true;
  }

  function showCursor({ clientX, clientY }) {
    const matrix = svg.getScreenCTM();
    if (!matrix) return hideCursor();
    const { x, y } = new DOMPoint(clientX, clientY).matrixTransform(matrix.inverse());
    if (x < padL || x > width - padR || y < padT || y > height - padB) return hideCursor();

    const idx = labels.reduce((best, _, i) =>
      Math.abs(xAt(i) - x) < Math.abs(xAt(best) - x) ? i : best, 0);
    cursorLine.setAttribute("x1", xAt(idx));
    cursorLine.setAttribute("x2", xAt(idx));
    cursorLine.setAttribute("opacity", "0.7");

    const lines = [formatShortTime(labels[idx], range)];
    for (const s of series) {
      const v = s.values[idx];
      const value = unit === "ms" ? formatMs(v) : Number.isFinite(v) ? (Math.round(v * 10) / 10) + unit : "—";
      lines.push(s.name + ": " + value);
    }
    tooltip.textContent = lines.join(" · ");
    tooltip.hidden = false;
  }

  svg.addEventListener("pointermove", showCursor);
  svg.addEventListener("pointerdown", showCursor);
  svg.addEventListener("pointerleave", (event) => { if (event.pointerType === "mouse") hideCursor(); });
  svg.addEventListener("pointercancel", hideCursor);

  wrap.append(svg, tooltip);
  const legend = node("div", undefined, "probe-legend");
  for (const s of series) {
    const item = node("span");
    item.append(node("span", undefined, "probe-legend-dot " + s.dotClass), document.createTextNode(s.name));
    legend.append(item);
  }
  wrap.append(legend);
  return wrap;
}

/** Build a daily upload/download traffic bar chart (local SVG). */
export function buildTrafficBarChart(dailyRows) {
  const wrap = node("div", undefined, "probe-chart-wrap");
  const rows = [...(dailyRows || [])].slice(0, 30).reverse();
  if (!rows.length) {
    wrap.append(node("p", "暂无每日流量统计数据", "meta"));
    return wrap;
  }
  const compact = window.matchMedia("(max-width: 600px)").matches;
  const width = compact ? 380 : 760;
  const height = 210;
  const padL = 62;
  const padR = 12;
  const padT = 16;
  const padB = 26;
  const innerW = width - padL - padR;
  const innerH = height - padT - padB;
  const peak = Math.max(1024, ...rows.map((r) => Math.max(r.rx_bytes || 0, r.tx_bytes || 0))) * 1.15;

  const svg = svgEl("svg", {
    viewBox: `0 0 ${width} ${height}`,
    class: "probe-chart-svg",
    role: "img",
    "aria-label": "每日流量趋势图",
  });

  for (let i = 0; i <= 3; i++) {
    const val = (peak / 3) * i;
    const y = padT + innerH - (val / peak) * innerH;
    svg.append(svgEl("line", {
      x1: padL, y1: y, x2: width - padR, y2: y, stroke: "#2d3748", "stroke-width": 1,
    }));
    const t = svgEl("text", { x: padL - 6, y: y + 4, "text-anchor": "end", fill: "#aab6cb", "font-size": 11 });
    t.textContent = formatBytes(val);
    svg.append(t);
  }

  const slot = innerW / rows.length;
  const barW = Math.max(2, Math.min(12, (slot - 3) / 2));
  const tooltip = node("div", "", "probe-chart-tooltip");
  tooltip.hidden = true;

  rows.forEach((r, idx) => {
    const gx = padL + idx * slot + slot / 2;
    const rxH = ((r.rx_bytes || 0) / peak) * innerH;
    const txH = ((r.tx_bytes || 0) / peak) * innerH;
    const rxBar = svgEl("rect", {
      x: (gx - barW - 1).toFixed(1), y: (padT + innerH - rxH).toFixed(1),
      width: barW.toFixed(1), height: Math.max(1, rxH).toFixed(1), rx: 1, class: "probe-bar-rx",
    });
    const txBar = svgEl("rect", {
      x: (gx + 1).toFixed(1), y: (padT + innerH - txH).toFixed(1),
      width: barW.toFixed(1), height: Math.max(1, txH).toFixed(1), rx: 1, class: "probe-bar-tx",
    });
    const hit = svgEl("rect", {
      x: (padL + idx * slot).toFixed(1), y: padT, width: slot.toFixed(1), height: innerH, fill: "transparent",
    });
    const show = () => {
      tooltip.textContent = `${r.day} · ↓ ${formatBytes(r.rx_bytes)} · ↑ ${formatBytes(r.tx_bytes)}`;
      tooltip.hidden = false;
    };
    hit.addEventListener("pointerenter", show);
    hit.addEventListener("pointerdown", show);
    svg.append(rxBar, txBar, hit);

    if (idx === 0 || idx === rows.length - 1 || idx === Math.floor(rows.length / 2)) {
      const t = svgEl("text", { x: gx, y: height - 6, "text-anchor": "middle", fill: "#aab6cb", "font-size": 11 });
      t.textContent = r.day.slice(5);
      svg.append(t);
    }
  });
  svg.addEventListener("pointerleave", (event) => { if (event.pointerType === "mouse") tooltip.hidden = true; });
  wrap.append(svg, tooltip);

  const legend = node("div", undefined, "probe-legend");
  const l1 = node("span"); l1.append(node("span", undefined, "probe-legend-dot probe-legend-rx"), document.createTextNode("入站 (下载)"));
  const l2 = node("span"); l2.append(node("span", undefined, "probe-legend-dot probe-legend-tx"), document.createTextNode("出站 (上传)"));
  legend.append(l1, l2);
  wrap.append(legend);
  return wrap;
}
