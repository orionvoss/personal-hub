// Optional presentation/input preferences only. Never store secrets or commands here.
const PREFIX = "personal-hub-preference-v1:";
const ZONE_KEY = "display-zone";
const DEFAULT_ZONE = "Asia/Hong_Kong";

export function readPreference<T = unknown>(key: string, fallback: T): T {
  try {
    const value = localStorage.getItem(PREFIX + key);
    return value === null ? fallback : (JSON.parse(value) as T);
  } catch {
    return fallback;
  }
}

export function writePreference(key: string, value: unknown): void {
  try {
    localStorage.setItem(PREFIX + key, JSON.stringify(value));
  } catch {
    // Blocked/full storage must not prevent editing or saving business data.
  }
}

let activeDisplayZone: string | undefined;

export function normalizeZone(value: unknown): string | null {
  if (typeof value !== "string" || !value || value.length > 100) return null;
  try {
    const zone = new Intl.DateTimeFormat("en", { timeZone: value }).resolvedOptions()
      .timeZone;
    return zone === "UTC" || /^[a-z_]+(?:\/[a-z_+\d-]+)+$/i.test(zone)
      ? zone
      : null;
  } catch {
    return null;
  }
}

export function readDisplayZone(): string {
  if (activeDisplayZone === undefined) {
    activeDisplayZone =
      normalizeZone(readPreference<unknown>(ZONE_KEY, null)) ?? DEFAULT_ZONE;
  }
  return activeDisplayZone;
}

export function saveDisplayZone(value: unknown): boolean {
  const zone = normalizeZone(value);
  if (!zone) return false;
  if (zone === readDisplayZone()) return true;
  activeDisplayZone = zone;
  writePreference(ZONE_KEY, zone);
  window.dispatchEvent(
    new CustomEvent("personal-hub-display-zone", { detail: { zone } }),
  );
  return true;
}

export function subscribeDisplayZone(handler: (zone: string) => void): () => void {
  const onEvent = () => handler(readDisplayZone());
  window.addEventListener("personal-hub-display-zone", onEvent);
  return () => window.removeEventListener("personal-hub-display-zone", onEvent);
}

export function localTimestamp(instant: string | number | Date): string {
  return new Date(instant).toLocaleString("zh-CN", {
    timeZone: readDisplayZone(),
    hourCycle: "h23",
  });
}

if (typeof window !== "undefined") {
  window.addEventListener("storage", (event) => {
    if (event.key !== PREFIX + ZONE_KEY) return;
    activeDisplayZone = undefined;
    window.dispatchEvent(
      new CustomEvent("personal-hub-display-zone", {
        detail: { zone: readDisplayZone() },
      }),
    );
  });
}
