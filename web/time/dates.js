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
    if (t.date) return full ? t.date + " 全天" : "全天";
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

// The compact range uses one date for same-day entries. Keep the original local
// datetime fields as the single representation used by drafts and DST resolution.
export function timeRange(prefix, clearChoice) {
  const field = (suffix) => document.getElementById(prefix + "-" + suffix);
  const day = field("start-date"), last = field("last-date"), start = field("start-clock"), end = field("end-clock");
  const expand = field("expand"), finalDate = field("last-date-field");
  let explicitEnd = false, automaticDuration = 0;
  const local = (date, clock) => date && clock ? date + "T" + clock : "";
  function sync() {
    for (const [which, value] of [["start", local(day.value, start.value)], ["end", local(last.value, end.value)]]) {
      if (field(which).value !== value) {
        field(which).value = value;
        clearChoice(which);
      }
    }
  }
  function showLast(open) {
    finalDate.hidden = !open;
    expand.setAttribute("aria-expanded", String(open));
    expand.textContent = open ? "同日" : "跨日";
    expand.title = open ? "结束日改为开始当天" : "单独选择结束日期";
    last.required = open;
  }
  function load(fallback, until = fallback, duration = 0) {
    const [a, firstTime] = field("start").value.split("T");
    const [b, lastTime] = field("end").value.split("T");
    day.value = fallback ?? a;
    last.value = until ?? b;
    for (const [input, value] of [[start, firstTime], [end, lastTime]]) {
      const seconds = value && value.length > 5 && value.slice(6) !== "00";
      input.step = seconds ? "1" : "60";
      input.value = value ? (seconds ? value : value.slice(0, 5)) : "";
    }
    explicitEnd = last.value !== day.value;
    automaticDuration = duration;
    showLast(explicitEnd);
    sync();
  }
  function move(date, previous = day.value) {
    if (date && previous && last.value && last.value >= previous) {
      const span = (calendarDate(last.value) - calendarDate(previous)) / 86400000;
      last.value = addDays(date, span);
    } else if (!explicitEnd) last.value = date;
    day.value = date;
    sync();
  }
  function changeClock(which) {
    if (which === "end") automaticDuration = 0;
    if (automaticDuration && start.value && day.value) {
      const endTime = new Date(day.value + "T" + start.value + "Z");
      endTime.setUTCMinutes(endTime.getUTCMinutes() + automaticDuration);
      end.value = endTime.toISOString().slice(11, 16);
    }
    if (!explicitEnd && day.value && start.value && end.value) {
      const overnight = end.valueAsNumber < start.valueAsNumber;
      last.value = overnight ? addDays(day.value, 1) : day.value;
      showLast(overnight);
    }
    sync();
  }
  day.addEventListener("change", () => move(day.value, field("start").value.slice(0, 10)));
  start.addEventListener("input", () => changeClock("start"));
  end.addEventListener("input", () => changeClock("end"));
  last.addEventListener("change", () => {
    automaticDuration = 0;
    explicitEnd = true;
    sync();
  });
  expand.addEventListener("click", () => {
    explicitEnd = finalDate.hidden;
    automaticDuration = 0;
    last.value = day.value;
    showLast(explicitEnd);
    sync();
    if (explicitEnd) last.focus();
    day.dispatchEvent(new Event("input", { bubbles: true }));
  });
  return { load, move };
}
