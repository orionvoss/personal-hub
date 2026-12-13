// Optional presentation/input preferences only. Never store drafts, secrets or commands here.
const prefix = "personal-hub-preference-v1:";

export function readPreference(key, fallback = null) {
  try {
    const value = localStorage.getItem(prefix + key);
    return value === null ? fallback : JSON.parse(value);
  } catch (_) { return fallback; }
}

export function writePreference(key, value) {
  try { localStorage.setItem(prefix + key, JSON.stringify(value)); }
  catch (_) { /* Blocked/full storage must not prevent editing or saving business data. */ }
}

let activeDisplayZone;
function normalizedZone(value) {
  if (typeof value !== "string" || !value || value.length > 100) return null;
  try {
    const zone = new Intl.DateTimeFormat("en", { timeZone: value }).resolvedOptions().timeZone;
    return zone === "UTC" || /^[a-z_]+(?:\/[a-z_+\d-]+)+$/i.test(zone) ? zone : null;
  } catch { return null; }
}

export function readDisplayZone() {
  return activeDisplayZone ??= normalizedZone(readPreference("display-zone")) ?? "Asia/Hong_Kong";
}

export function saveDisplayZone(value) {
  const zone = normalizedZone(value);
  if (!zone) return false;
  if (zone === readDisplayZone()) return true;
  activeDisplayZone = zone;
  writePreference("display-zone", zone);
  window.dispatchEvent(new CustomEvent("personal-hub-display-zone", { detail: { zone } }));
  return true;
}

export function localTimestamp(instant) {
  return new Date(instant).toLocaleString("zh-CN", { timeZone: readDisplayZone(), hourCycle: "h23" });
}

if (typeof window !== "undefined") window.addEventListener("storage", (event) => {
  if (event.key !== prefix + "display-zone") return;
  activeDisplayZone = undefined;
  window.dispatchEvent(new CustomEvent("personal-hub-display-zone", { detail: { zone: readDisplayZone() } }));
});
