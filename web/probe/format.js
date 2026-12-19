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
    available: { label: "平台支持", cls: "is-ok" },
    partial: { label: "入口可达", cls: "is-warn" },
    region_blocked: { label: "地区不支持", cls: "is-bad" },
    connect_failed: { label: "连接失败", cls: "is-bad" },
    uncertain: { label: "无法确认", cls: "" },
  }[st] || { label: st || "未知", cls: "" };
}

export function netStatusLabel(st) {
  return {
    ok: "连接成功",
    timeout: "连接超时",
    refused: "目标拒绝连接",
    network_error: "连接异常",
    unsupported: "协议/地址族不支持",
    no_samples: "无有效样本",
  }[st] || st;
}

export function ipStatusMeta(st) {
  return {
    ok: { label: "已获取", cls: "is-ok" },
    not_configured: { label: "未配置 Key", cls: "" },
    quota_exceeded: { label: "额度耗尽", cls: "is-warn" },
    failed: { label: "查询失败", cls: "is-bad" },
    unsupported: { label: "不支持", cls: "" },
  }[st] || { label: st || "未知", cls: "" };
}
