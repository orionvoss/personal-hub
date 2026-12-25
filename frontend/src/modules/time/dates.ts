import { readPreference, writePreference } from "@/core/preferences";
import type { TodoPlanSlot, WorkspaceIO } from "@/core/types";
import type {
  CalendarCategory,
  CalendarEventItem,
  CalendarTabKey,
  CalendarViewMode,
  DstChoiceState,
  EventTime,
  OriginalLocalInstant,
  ResolveTimeResponse,
  TimeDisplayPreferences,
  TodoDueFilter,
  TodoPlanFilter,
  TodoStatusFilter,
} from "./types";

export function calendarDate(value: string): Date {
  const d = new Date(`${value}T12:00:00Z`);
  if (!Number.isFinite(d.valueOf())) {
    throw new Error("请选择有效日期。");
  }
  return d;
}

export function isoDate(d: Date): string {
  return d.toISOString().slice(0, 10);
}

export function addDays(value: string, days: number): string {
  const d = calendarDate(value);
  d.setUTCDate(d.getUTCDate() + days);
  return isoDate(d);
}

export function daySpan(startDay: string, endDay: string): number {
  return Math.round(
    (calendarDate(endDay).getTime() - calendarDate(startDay).getTime()) /
      86_400_000,
  );
}

export function isoWeekday(day: string): number {
  return ((calendarDate(day).getUTCDay() + 6) % 7) + 1;
}

export function normalizeLocalDateTime(local: string): string {
  if (local.length === 16) return `${local}:00`;
  return local;
}

export function combineDateClock(date: string, clock: string): string {
  if (!date || !clock) return "";
  return normalizeLocalDateTime(`${date}T${clock}`);
}

export function splitLocalForClock(local: string): {
  date: string;
  clock: string;
  hasSeconds: boolean;
} {
  const [date = "", timePart = ""] = local.split("T");
  const hasSeconds = timePart.length > 5 && timePart.slice(6) !== "00";
  const clock = timePart
    ? hasSeconds
      ? timePart.slice(0, 8)
      : timePart.slice(0, 5)
    : "";
  return { date, clock, hasSeconds };
}

export function advanceClockMinutes(
  date: string,
  clock: string,
  minutes: number,
): string {
  if (!date || !clock) return "";
  const full = clock.length === 5 ? `${clock}:00` : clock;
  const dt = new Date(`${date}T${full}Z`);
  if (!Number.isFinite(dt.getTime())) return clock;
  dt.setUTCMinutes(dt.getUTCMinutes() + minutes);
  return dt.toISOString().slice(11, 16);
}

export function clockToMinutes(clock: string): number | null {
  const match = /^(\d{2}):(\d{2})(?::(\d{2}))?$/.exec(clock);
  if (!match) return null;
  const h = Number(match[1]);
  const m = Number(match[2]);
  const s = Number(match[3] ?? "0");
  return h * 60 + m + s / 60;
}

export interface ZonedParts {
  date: string;
  time: string;
  offset: string;
}

export interface TimeDisplay {
  parts: (instant: string, tz?: string) => ZonedParts;
  timeLabel: (event: Pick<CalendarEventItem, "data">, full?: boolean) => string;
  slotLabel: (slot: TodoPlanSlot, full?: boolean) => string;
  localInput: (instant: string, tz?: string) => string;
  managedTimeLabel: (eventTime: EventTime) => string;
  coversDay: (t: EventTime | TodoPlanSlot, day: string) => boolean;
  clear: () => void;
}

export function createTimeDisplay(getZone: () => string): TimeDisplay {
  let formatter: Intl.DateTimeFormat | null = null;
  let formatterZone: string | null = null;
  const partCache = new Map<string, ZonedParts>();

  function parts(instant: string, tz = getZone()): ZonedParts {
    const key = `${tz}|${instant}`;
    const cached = partCache.get(key);
    if (cached) return cached;
    if (formatterZone !== tz || !formatter) {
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
    const map = Object.fromEntries(
      formatter.formatToParts(new Date(instant)).map((p) => [p.type, p.value]),
    );
    const result: ZonedParts = {
      date: `${String(map.year ?? "0000").padStart(4, "0")}-${map.month}-${map.day}`,
      time: `${map.hour}:${map.minute}:${map.second}`,
      offset: map.timeZoneName ?? "",
    };
    partCache.set(key, result);
    return result;
  }

  function formatTimedRange(startAt: string, endAt: string, full: boolean): string {
    const a = parts(startAt);
    const b = parts(endAt);
    if (a.offset !== b.offset) {
      return `${a.date} ${a.time.slice(0, 5)} ${a.offset} → ${b.date} ${b.time.slice(0, 5)} ${b.offset}`;
    }
    if (a.date !== b.date || full) {
      return `${a.date} ${a.time.slice(0, 5)} → ${b.date} ${b.time.slice(0, 5)}`;
    }
    return `${a.time.slice(0, 5)}–${b.time.slice(0, 5)}`;
  }

  function timeLabel(
    event: Pick<CalendarEventItem, "data">,
    full = false,
  ): string {
    const t = event.data.time;
    if (t.type === "date") {
      return full ? `${t.date} · 关键节点` : "关键节点";
    }
    if (t.type === "instant") {
      const local = parts(t.at);
      return `${full ? `${local.date} ` : ""}${local.time.slice(0, 5)} · 关键节点`;
    }
    if (t.type === "all_day") {
      return t.end_date === addDays(t.start_date, 1)
        ? "全天"
        : `全天 · ${t.start_date} 至 ${addDays(t.end_date, -1)}`;
    }
    return formatTimedRange(t.start_at, t.end_at, full);
  }

  function slotLabel(slot: TodoPlanSlot, full = false): string {
    if (slot.date) {
      return full ? `${slot.date} 全天` : "全天";
    }
    if (slot.start_at && slot.end_at) {
      return formatTimedRange(slot.start_at, slot.end_at, full);
    }
    return "";
  }

  function localInput(instant: string, tz = getZone()): string {
    const p = parts(instant, tz);
    return `${p.date}T${p.time}`;
  }

  function managedTimeLabel(eventTime: EventTime): string {
    if (eventTime.type === "date") return `${eventTime.date} · 关键节点`;
    if (eventTime.type === "instant") {
      const local = parts(eventTime.at);
      return `${local.date} ${local.time} ${local.offset} · 重复依据 ${eventTime.time_zone}`;
    }
    if (eventTime.type === "all_day") {
      return `${eventTime.start_date} 至 ${addDays(eventTime.end_date, -1)}（全天，日期包含）`;
    }
    const a = parts(eventTime.start_at);
    const b = parts(eventTime.end_at);
    return `${a.date} ${a.time} ${a.offset} → ${b.date} ${b.time} ${b.offset} · 重复依据 ${eventTime.time_zone}`;
  }

  function coversDay(t: EventTime | TodoPlanSlot, day: string): boolean {
    if ("type" in t) {
      if (t.type === "instant") return parts(t.at).date === day;
      if (t.type === "date") return t.date === day;
      if (t.type === "all_day") return t.start_date <= day && t.end_date > day;
    } else if (t.date) {
      return t.date === day;
    }
    const startAt = t.start_at ?? "";
    const endAt = t.end_at ?? "";
    if (!startAt || !endAt) return false;
    const start = parts(startAt);
    const end = parts(endAt);
    const fractional = endAt.split(".")[1]?.slice(0, -1) ?? "";
    const zeroMidnight = end.time === "00:00:00" && !/[1-9]/.test(fractional);
    return start.date <= day && end.date >= day && !(end.date === day && zeroMidnight);
  }

  return {
    parts,
    timeLabel,
    slotLabel,
    localInput,
    managedTimeLabel,
    coversDay,
    clear: () => partCache.clear(),
  };
}

export function calendarRange(
  selected: string,
  view: CalendarViewMode,
): [string, string] {
  const d = calendarDate(selected);
  const weekday = (d.getUTCDay() + 6) % 7;
  if (view === "week") {
    const start = addDays(selected, -weekday);
    return [start, addDays(start, 7)];
  }
  const first = `${selected.slice(0, 8)}01`;
  const start = addDays(first, -((calendarDate(first).getUTCDay() + 6) % 7));
  const next = calendarDate(first);
  next.setUTCMonth(next.getUTCMonth() + 1);
  const weeks = Math.ceil(
    (calendarDate(isoDate(next)).getTime() - calendarDate(start).getTime()) /
      86_400_000 /
      7,
  );
  return [start, addDays(start, weeks * 7)];
}

export type ResolveLocalResult =
  | { ok: true; instant: string; unchanged: boolean }
  | { ok: false; choice: DstChoiceState; message: string };

export async function resolveLocalTime({
  io,
  local,
  timeZone,
  original,
  checkZone = false,
  choice,
  label,
}: {
  io: WorkspaceIO;
  local: string;
  timeZone: string;
  original: OriginalLocalInstant | null;
  checkZone?: boolean;
  choice: DstChoiceState | null;
  label: string;
}): Promise<ResolveLocalResult> {
  const normalized = normalizeLocalDateTime(local);
  if (
    original &&
    normalized === normalizeLocalDateTime(original.local) &&
    (!checkZone || timeZone === original.zone)
  ) {
    return { ok: true, instant: original.at, unchanged: true };
  }
  const key = `${normalized}|${timeZone}`;
  if (choice && choice.key === key && choice.value) {
    return { ok: true, instant: choice.value, unchanged: false };
  }
  const result = await io.api<ResolveTimeResponse>(
    "/calendar/resolve-time",
    "POST",
    { local: normalized, time_zone: timeZone },
  );
  const single = result.candidates[0];
  if (result.candidates.length === 1 && single) {
    return { ok: true, instant: single.instant, unchanged: false };
  }
  const nextChoice: DstChoiceState =
    choice && choice.key === key
      ? choice
      : {
          key,
          value: "",
          options: result.candidates.map((c, index) => ({
            label: `${index === 0 ? "较早一次" : "较晚一次"} · ${c.offset_time}`,
            value: c.instant,
          })),
        };
  return {
    ok: false,
    choice: nextChoice,
    message: `${label}存在夏令时歧义，请明确选择偏移，再保存。`,
  };
}

// Persistent presentation preferences matching legacy keys for seamless migration.
const DISPLAY_PREF_KEY = "time-display";
const TAB_PREF_KEY = "workspace-tab:/calendar";
const PROJECT_PREF_KEY = "time-project";

const ALL_CATEGORIES: CalendarCategory[] = [
  "events",
  "todo_plans",
  "todo_deadlines",
];
const VALID_VIEWS: CalendarViewMode[] = ["month", "week"];
const VALID_STATUSES: TodoStatusFilter[] = [
  "all",
  "incomplete",
  "completed",
  "skipped",
];
const VALID_DUES: TodoDueFilter[] = [
  "all",
  "today",
  "overdue",
  "future",
  "none",
];
const VALID_PLANS: TodoPlanFilter[] = ["all", "today", "none"];
const VALID_TABS = new Set<CalendarTabKey>([
  "calendar-panel",
  "todos-panel",
  "projects-panel",
  "reminders-panel",
]);

export function readTimeDisplay(): TimeDisplayPreferences {
  const raw = readPreference<unknown>(DISPLAY_PREF_KEY, null);
  const result: TimeDisplayPreferences = {
    view: "month",
    categories: [...ALL_CATEGORIES],
    status: "all",
    due: "all",
    plan: "all",
    recurring: "true",
  };
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return result;
  const value = raw as Record<string, unknown>;
  if (typeof value.view === "string" && VALID_VIEWS.includes(value.view as CalendarViewMode)) {
    result.view = value.view as CalendarViewMode;
  }
  if (
    typeof value.status === "string" &&
    VALID_STATUSES.includes(value.status as TodoStatusFilter)
  ) {
    result.status = value.status as TodoStatusFilter;
  }
  if (typeof value.due === "string" && VALID_DUES.includes(value.due as TodoDueFilter)) {
    result.due = value.due as TodoDueFilter;
  }
  if (typeof value.plan === "string" && VALID_PLANS.includes(value.plan as TodoPlanFilter)) {
    result.plan = value.plan as TodoPlanFilter;
  }
  if (value.recurring === "true" || value.recurring === "false") {
    result.recurring = value.recurring;
  }
  if (
    Array.isArray(value.categories) &&
    value.categories.every((cat) => ALL_CATEGORIES.includes(cat as CalendarCategory))
  ) {
    result.categories = [...new Set(value.categories as CalendarCategory[])];
  }
  return result;
}

export function saveTimeDisplay(value: TimeDisplayPreferences): void {
  writePreference(DISPLAY_PREF_KEY, value);
}

export function readRememberedCalendarTab(): CalendarTabKey {
  const saved = readPreference<unknown>(TAB_PREF_KEY, "calendar-panel");
  return typeof saved === "string" && VALID_TABS.has(saved as CalendarTabKey)
    ? (saved as CalendarTabKey)
    : "calendar-panel";
}

export function writeRememberedCalendarTab(tab: CalendarTabKey): void {
  writePreference(TAB_PREF_KEY, tab);
}

export function readRememberedProjectId(): string | null {
  const saved = readPreference<unknown>(PROJECT_PREF_KEY, null);
  return typeof saved === "string" && saved ? saved : null;
}

export function writeRememberedProjectId(id: string | null): void {
  writePreference(PROJECT_PREF_KEY, id);
}
