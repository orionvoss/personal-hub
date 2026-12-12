function calendarDate(value) {
  const d = new Date(value + "T12:00:00Z");
  if (!Number.isFinite(d.valueOf())) throw new Error("请选择有效日期。");
  return d;
}
function iso(d) {
  return d.toISOString().slice(0, 10);
}
function addDays(value, days) {
  const d = calendarDate(value);
  d.setUTCDate(d.getUTCDate() + days);
  return iso(d);
}
export { calendarDate, iso, addDays };
export function createTimeDisplay(getZone) {
  let formatter = null,
    formatterZone = null;
  const partCache = new Map();
  function parts(instant, tz = getZone()) {
    const key = tz + "|" + instant;
    if (partCache.has(key)) return partCache.get(key);
    if (formatterZone !== tz) {
      formatter = new Intl.DateTimeFormat("en-CA", {
        timeZone: tz,
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
        hour: "2-digit",
        minute: "2-digit",
        second: "2-digit",
        hourCycle: "h23",
        timeZoneName: "shortOffset",
      });
      formatterZone = tz;
    }
    const p = Object.fromEntries(
      formatter.formatToParts(new Date(instant)).map((p) => [p.type, p.value]),
    );
    const result = {
      date: p.year.padStart(4, "0") + "-" + p.month + "-" + p.day,
      time: p.hour + ":" + p.minute + ":" + p.second,
      offset: p.timeZoneName,
    };
    partCache.set(key, result);
    return result;
  }
  function timeLabel(e, full = false) {
    const t = e.data.time;
    if (t.type === "date") return full ? t.date + " · 关键节点" : "关键节点";
    if (t.type === "instant") {
      const local = parts(t.at);
      return (full ? local.date + " " : "") + local.time.slice(0, 5) + " · 关键节点";
    }
    if (t.type === "all_day")
      return t.end_date === addDays(t.start_date, 1)
        ? "全天"
        : "全天 · " + t.start_date + " 至 " + addDays(t.end_date, -1);
    const a = parts(t.start_at),
      b = parts(t.end_at);
    if (a.offset !== b.offset)
      return (
        a.date +
        " " +
        a.time.slice(0, 5) +
        " " +
        a.offset +
        " → " +
        b.date +
        " " +
        b.time.slice(0, 5) +
        " " +
        b.offset
      );
    if (a.date !== b.date || full)
      return a.date + " " + a.time.slice(0, 5) + " → " + b.date + " " + b.time.slice(0, 5);
    return a.time.slice(0, 5) + "–" + b.time.slice(0, 5);
  }
  function localInput(instant, tz) {
    const p = parts(instant, tz);
    return p.date + "T" + p.time;
  }
  return { parts, timeLabel, localInput, clear: () => partCache.clear() };
}
