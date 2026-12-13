import { readDisplayZone, readPreference, writePreference } from "/assets/shared/preferences.js";

const kinds = ["expense", "income", "transfer"];
const preferenceKey = (generation) => "finance-entry:" + generation;

export function businessClock(value = new Date()) {
  const parts = new Intl.DateTimeFormat("en-CA", {
    timeZone: readDisplayZone(), year: "numeric", month: "2-digit", day: "2-digit",
    hour: "2-digit", minute: "2-digit", hourCycle: "h23",
  }).formatToParts(value);
  const part = (type) => parts.find((item) => item.type === type).value;
  return { date: `${part("year")}-${part("month")}-${part("day")}`, minute: `${part("hour")}:${part("minute")}` };
}

export function entryEndpointAvailable(endpoint, date, today) {
  if (!endpoint || typeof date !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(date) ||
      date < "0001-01-01" || date > today || endpoint.start_date > date) return false;
  const parsed = new Date(date + "T00:00:00Z");
  return Number.isFinite(parsed.getTime()) && parsed.toISOString().slice(0, 10) === date;
}

export function entryDefaults({ generation, reference, offline, endpoint, source, selectedDate, kind = source?.kind || "expense" }) {
  const clock = businessClock(),
    date = selectedDate === undefined ? (offline && reference.today !== clock.date ? "" : reference.today) : selectedDate,
    stored = readPreference(preferenceKey(generation), {}),
    preference = stored && typeof stored === "object" ? stored[kind] : null;
  const leg = (side) => {
    if ((kind === "income" && side === "from") || (kind === "expense" && side === "to")) return null;
    const saved = source ? source[side] : preference?.[side],
      current = typeof saved?.endpoint === "string" ? endpoint(saved.endpoint) : null;
    // A remembered selection is useful only while the same currency is available on this date.
    const valid = entryEndpointAvailable(current, date, reference.today) &&
      (source || current.currency === saved.currency);
    return { endpoint: valid ? current.id : "", amount: "" };
  };
  return {
    kind: kinds.includes(kind) ? kind : "expense", date, minute: clock.minute,
    from: leg("from"), to: leg("to"), category: source?.category ?? "其他",
    note: "", included_in_budget: source?.included_in_budget ?? true,
  };
}

// A reliable receipt is the only place that calls this. Amounts, dates and notes are never preferences.
export function rememberEntryPreference(generation, data, endpoint) {
  if (!generation || data?.type !== "transaction" || !kinds.includes(data.kind)) return;
  const stored = readPreference(preferenceKey(generation), {}),
    preferences = {};
  for (const kind of kinds) {
    const previous = stored && typeof stored === "object" ? stored[kind] : null;
    if (previous && typeof previous === "object") preferences[kind] = previous;
  }
  preferences[data.kind] = {};
  for (const side of ["from", "to"]) {
    const current = data[side] && endpoint(data[side].endpoint);
    if (current) preferences[data.kind][side] = { endpoint: current.id, currency: current.currency };
  }
  writePreference(preferenceKey(generation), preferences);
}
