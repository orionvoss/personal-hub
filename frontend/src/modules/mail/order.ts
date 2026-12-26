import type { MailAccountData, MailMessageData, MailMessageSnapshot } from "./types";

// Keep aligned with src/modules/mail/queries.rs. Source timestamps remain unchanged;
// Date millisecond precision is never used as the complete ordering key.
const asciiLower = (value: string | null | undefined): string =>
  (value || "").replace(/[A-Z]/g, (ch) => ch.toLowerCase());

export interface MessageTimeInfo {
  timestamp: string | null;
  label: "已发" | "收件" | "无时间";
  fallback: boolean;
}

export function messageTime(
  data: MailMessageData,
  account: MailAccountData | null | undefined,
): MessageTimeInfo {
  const outgoing =
    Boolean(account?.address) &&
    asciiLower(data.from?.address) === asciiLower(account?.address);
  const primary = outgoing ? data.sent_at : data.received_at;
  const fallback = outgoing ? data.received_at : data.sent_at;
  const timestamp = primary || fallback;
  const label: MessageTimeInfo["label"] = !timestamp
    ? "无时间"
    : outgoing === Boolean(primary)
      ? "已发"
      : "收件";
  return { timestamp, label, fallback: !primary && Boolean(fallback) };
}

function parsePreciseInstant(value: string | null): [number, number] | null {
  if (!value) return null;
  const parts = value.match(
    /^(.*[Tt ]\d{2}:\d{2}:)(\d{2})(?:\.(\d+))?([Zz]|[+-]\d{2}:\d{2})$/,
  );
  if (!parts) {
    throw new Error("邮件时间格式无法排序，请联网重新载入。");
  }
  const leap = parts[2] === "60";
  const seconds = Date.parse(`${parts[1]}${leap ? "59" : parts[2]}${parts[4]}`) / 1000;
  const nanos =
    Number((parts[3] || "").padEnd(9, "0").slice(0, 9)) +
    (leap ? 1_000_000_000 : 0);
  if (!Number.isFinite(seconds)) {
    throw new Error("邮件时间无法排序，请联网重新载入。");
  }
  return [seconds, nanos];
}

export function orderMessages(
  rows: MailMessageSnapshot[],
  accountFor: (accountId: string) => MailAccountData | null | undefined,
): MailMessageSnapshot[] {
  return rows
    .map((row) => ({
      row,
      time: row.data
        ? parsePreciseInstant(
            messageTime(row.data, accountFor(row.data.account_id)).timestamp,
          )
        : null,
    }))
    .sort((a, b) => {
      if (!a.time && b.time) return 1;
      if (a.time && !b.time) return -1;
      if (a.time && b.time) {
        const diff = b.time[0] - a.time[0] || b.time[1] - a.time[1];
        if (diff) return diff;
      }
      return a.row.id < b.row.id ? -1 : a.row.id > b.row.id ? 1 : 0;
    })
    .map(({ row }) => row);
}

export function formatMailTimestamp(
  value: string | null | undefined,
  timeZone: string,
): string {
  const date = value ? new Date(value) : null;
  if (!date || !Number.isFinite(date.getTime())) return "时间未知";
  try {
    return new Intl.DateTimeFormat("zh-CN", {
      timeZone,
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      hourCycle: "h23",
    }).format(date);
  } catch {
    return "时间未知";
  }
}

export function formatMailUnix(seconds: number | null, timeZone: string): string {
  if (seconds === null || !Number.isFinite(seconds)) return "—";
  try {
    return new Intl.DateTimeFormat("zh-CN", {
      timeZone,
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hourCycle: "h23",
    }).format(new Date(seconds * 1000));
  } catch {
    return String(seconds);
  }
}
