import type { FinanceTransactionData } from "./types";

export const FINANCE_KIND_LABELS: Record<
  FinanceTransactionData["kind"],
  string
> = {
  income: "收入",
  expense: "支出",
  transfer: "转账",
  adjustment: "余额调整",
};

// Pure string formatting: NEVER parse exact monetary amounts as floating-point numbers.
export function formatExactAmount(exact: string): string {
  const [whole = "0", fraction = ""] = exact.split(".");
  return `${whole}.${fraction.padEnd(2, "0")}`;
}

export function nextIsoDay(day: string): string {
  return new Date(Date.parse(`${day}T12:00:00Z`) + 86_400_000)
    .toISOString()
    .slice(0, 10);
}

export function getTodayInZone(zone: string, now = new Date()): string {
  const formatter = new Intl.DateTimeFormat("en-CA", {
    timeZone: zone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  });
  const parts = Object.fromEntries(
    formatter.formatToParts(now).map(({ type, value }) => [type, value]),
  );
  return `${parts.year}-${parts.month}-${parts.day}`;
}

export function formatWeekdayInZone(isoDay: string, zone: string): string {
  try {
    return new Intl.DateTimeFormat("zh-CN", {
      timeZone: zone,
      month: "long",
      day: "numeric",
      weekday: "long",
    }).format(new Date(`${isoDay}T12:00:00Z`));
  } catch {
    return isoDay;
  }
}

export function formatLocalTimeInZone(
  instant: string,
  zone: string,
  referenceDay: string,
): string {
  const dateFormat = new Intl.DateTimeFormat("en-CA", {
    timeZone: zone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  });
  const clockFormat = new Intl.DateTimeFormat("zh-CN", {
    timeZone: zone,
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  });
  const date = new Date(instant);
  const parts = Object.fromEntries(
    dateFormat.formatToParts(date).map(({ type, value }) => [type, value]),
  );
  const dateLabel = `${parts.year}-${parts.month}-${parts.day}`;
  return (dateLabel === referenceDay ? "" : `${dateLabel} `) + clockFormat.format(date);
}

export function formatZonePreview(zone: string, now = new Date()): string {
  try {
    return new Intl.DateTimeFormat("zh-CN", {
      timeZone: zone,
      month: "long",
      day: "numeric",
      weekday: "short",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hourCycle: "h23",
      timeZoneName: "shortOffset",
    }).format(now);
  } catch {
    return "无效时区";
  }
}

export function formatUnixInZone(seconds: number, zone: string): string {
  try {
    return new Intl.DateTimeFormat("zh-CN", {
      timeZone: zone,
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      hourCycle: "h23",
    }).format(new Date(seconds * 1000));
  } catch {
    return new Date(seconds * 1000).toLocaleString("zh-CN");
  }
}
