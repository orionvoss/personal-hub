import { readDisplayZone } from "/assets/shared/preferences.js";

export function formatBytes(bytes) {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes)) return "—";
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  let v = Math.max(0, Number(bytes));
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return (v >= 100 || i === 0 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2)) + " " + units[i];
}

export function formatSpecBytes(bytes) {
  if (!bytes || !Number.isFinite(bytes)) return "—";
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1024) return (gb / 1024).toFixed(1) + "TB";
  if (gb >= 1) return (gb % 1 === 0 ? gb.toFixed(0) : gb.toFixed(1)) + "GB";
  return Math.round(bytes / (1024 * 1024)) + "MB";
}

export function formatSpeed(bps) {
  if (bps === null || bps === undefined || !Number.isFinite(bps)) return "—";
  return formatBytes(bps) + "/s";
}

export function formatPct(val) {
  if (val === null || val === undefined || !Number.isFinite(val)) return "—";
  return Math.round(val) + "%";
}

export function formatMs(val) {
  if (val === null || val === undefined || !Number.isFinite(val)) return "—";
  const rounded = Math.round(val * 10) / 10;
  // Keep the actual reading if rounding would cross a history color boundary.
  return (latencyToneClass(rounded) === latencyToneClass(val) ? rounded : val) + "ms";
}

export function formatUptime(secs) {
  if (!Number.isFinite(secs) || secs < 0) return "—";
  const days = Math.floor(secs / 86400);
  const hours = Math.floor((secs % 86400) / 3600);
  if (days >= 1) return "运行 " + days + " 天";
  if (hours >= 1) return "运行 " + hours + " 小时";
  return "运行 " + Math.max(1, Math.floor(secs / 60)) + " 分钟";
}

export function formatRelativeTime(tsSecs, nowSecs) {
  if (!tsSecs) return "从未上报";
  const diff = Math.max(0, (nowSecs || Math.floor(Date.now() / 1000)) - tsSecs);
  if (diff < 60) return "刚刚";
  if (diff < 3600) return Math.floor(diff / 60) + " 分钟前";
  if (diff < 86400) return Math.floor(diff / 3600) + " 小时前";
  return Math.floor(diff / 86400) + " 天前";
}

export function formatDateTime(tsSecs) {
  if (!tsSecs) return "—";
  return new Date(tsSecs * 1000).toLocaleString("zh-CN", {
    timeZone: readDisplayZone(),
    hourCycle: "h23",
  });
}

export function formatShortTime(tsSecs, range) {
  if (!tsSecs) return "";
  const opts = range === "24h"
    ? { timeZone: readDisplayZone(), hour: "2-digit", minute: "2-digit", hourCycle: "h23" }
    : { timeZone: readDisplayZone(), month: "2-digit", day: "2-digit", hour: "2-digit", hourCycle: "h23" };
  return new Date(tsSecs * 1000).toLocaleString("zh-CN", opts);
}

export function formatCycleRange(startStr, endStr) {
  if (!startStr || !endStr) return "";
  const p = (s) => {
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s);
    return m ? { y: Number(m[1]), m: Number(m[2]), d: Number(m[3]) } : null;
  };
  const s = p(startStr);
  const e = p(endStr);
  if (!s || !e) return `${startStr} 至 ${endStr}`;
  if (s.y === e.y && s.m === e.m) return `${s.m} 月 ${s.d} 日至 ${e.d} 日`;
  if (s.y === e.y) return `${s.m} 月 ${s.d} 日至 ${e.m} 月 ${e.d} 日`;
  return `${s.y} 年 ${s.m} 月 ${s.d} 日至 ${e.y} 年 ${e.m} 月 ${e.d} 日`;
}

export function barToneClass(pct) {
  if (pct === null || pct === undefined || !Number.isFinite(pct)) return "";
  if (pct >= 85) return "is-high";
  if (pct >= 65) return "is-warn";
  return "is-ok";
}

export function latencyToneClass(ms) {
  if (ms === null || ms === undefined || !Number.isFinite(ms)) return "is-missing";
  if (ms < 200) return "is-good";
  if (ms < 300) return "is-mid";
  return "is-bad";
}

export const carrierLabel = (c) => ({ telecom: "电信", unicom: "联通", mobile: "移动" })[c] || c;
export const regionLabel = (r) => ({ bj: "北京", sh: "上海", gd: "广东" })[r] || r;
export const cycleLabel = (c) => ({
  monthly: "月付", quarterly: "季付", semiannual: "半年付",
  annual: "年付", biennial: "两年付", triennial: "三年付",
})[c] || "—";
export const trafficModeLabel = (m) => ({
  both: "双向累计", outbound: "仅出站", inbound: "仅入站",
})[m] || m;

export function serviceStatusMeta(st) {
  return {
    available: { label: "可用", cls: "is-ok" },
    partial: { label: "部分可用", cls: "is-warn" },
    region_blocked: { label: "地区受限", cls: "is-bad" },
    connect_failed: { label: "连接失败", cls: "is-bad" },
    uncertain: { label: "无法确认", cls: "" },
  }[st] || { label: st || "未知", cls: "" };
}

export function netStatusLabel(st) {
  return {
    ok: "正常",
    timeout: "超时",
    refused: "拒绝",
    network_error: "异常",
    unsupported: "不支持",
    no_samples: "无样本",
  }[st] || st;
}

export function ipStatusMeta(st) {
  return {
    ok: { label: "正常", cls: "is-ok" },
    not_configured: { label: "未配 Key", cls: "" },
    quota_exceeded: { label: "已限额", cls: "is-warn" },
    failed: { label: "失败", cls: "is-bad" },
    unsupported: { label: "不支持", cls: "" },
  }[st] || { label: st || "未知", cls: "" };
}

export function riskLevelMeta(level) {
  const key = String(level || "").trim().toLowerCase();
  return {
    low: { label: "低风险", cls: "is-ok" },
    medium: { label: "中风险", cls: "is-warn" },
    high: { label: "高风险", cls: "is-bad" },
    "very high": { label: "极高风险", cls: "is-bad" },
    very_high: { label: "极高风险", cls: "is-bad" },
  }[key] || { label: level || "—", cls: "" };
}

export function speedtestPresetLabel(p) {
  return ({ small: "轻量", medium: "标准" })[p] || p || "—";
}

export function speedtestStatusMeta(st) {
  return {
    completed: { label: "完成", cls: "is-ok" },
    cancelled: { label: "已取消", cls: "" },
    failed: { label: "失败", cls: "is-bad" },
  }[st] || { label: st || "—", cls: "" };
}

export function taskStateLabel(st) {
  return {
    pending: "等待节点",
    dispatched: "已下发",
    running: "执行中",
    completed: "已完成",
    failed: "失败",
    cancelled: "已取消",
  }[st] || st || "—";
}

export function formatTaskLabel(task, extra = {}) {
  const type = typeof task === "string" ? task : task?.type;
  const serviceName = extra.service_label || extra.service_id || task?.service_id;
  if (type === "service_check") return serviceName ? `${serviceName}检测` : "服务检测";
  return {
    collect_metrics: "资源采集",
    net_quality: "三网延迟检测",
    public_ip: "公网 IP 检测",
    ip_quality: "IP 质量查询",
    speedtest: "带宽测速",
  }[type] || "检测任务";
}
