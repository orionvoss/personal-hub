// Keep this rule aligned with mail/queries/messages.rs. Source timestamps stay
// unchanged; Date's millisecond precision is never used as the complete key.
const asciiLower = (value) => (value || "").replace(/[A-Z]/g, (c) => c.toLowerCase());
export function messageTime(data, account) {
  const outgoing = !!account?.address &&
    asciiLower(data.from?.address) === asciiLower(account.address);
  const primary = outgoing ? data.sent_at : data.received_at,
    fallback = outgoing ? data.received_at : data.sent_at,
    timestamp = primary || fallback,
    label = !timestamp ? "无时间" : (outgoing === !!primary ? "已发" : "收件");
  return { timestamp, label, fallback: !primary && !!fallback };
}
function instant(value) {
  if (!value) return null;
  const parts = value.match(/^(.*[Tt ]\d{2}:\d{2}:)(\d{2})(?:\.(\d+))?([Zz]|[+-]\d{2}:\d{2})$/);
  if (!parts) throw new Error("邮件时间格式无法排序，请联网重新载入。");
  const leap = parts[2] === "60",
    seconds = Date.parse(parts[1] + (leap ? "59" : parts[2]) + parts[4]) / 1000,
    nanos = Number((parts[3] || "").padEnd(9, "0").slice(0, 9)) + (leap ? 1_000_000_000 : 0);
  if (!Number.isFinite(seconds)) throw new Error("邮件时间无法排序，请联网重新载入。");
  return [seconds, nanos];
}
export function orderMessages(rows, accountFor) {
  return rows.map((row) => ({ row, time: instant(messageTime(row.data, accountFor(row.data.account_id)).timestamp) }))
    .sort((a, b) => {
      if (!a.time && b.time) return 1;
      if (a.time && !b.time) return -1;
      if (a.time && b.time) {
        const difference = b.time[0] - a.time[0] || b.time[1] - a.time[1];
        if (difference) return difference;
      }
      return a.row.id < b.row.id ? -1 : a.row.id > b.row.id ? 1 : 0;
    }).map(({ row }) => row);
}
