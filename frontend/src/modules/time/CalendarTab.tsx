import {
  ChevronLeft,
  ChevronRight,
  Filter,
  Plus,
  Repeat,
  Search,
  X,
} from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import type { Todo, TodoOccurrence } from "@/core/types";
import { cn } from "@/lib/utils";
import { addDays, type TimeDisplay } from "./dates";
import { ruleSummary, WEEKDAY_LABELS } from "./recurrence";
import type {
  CalendarCategory,
  CalendarEventItem,
  CalendarViewMode,
  TodoPlanProjection,
} from "./types";
import {
  isValidCalendarDate,
  trimUnicodeWhitespace,
  utf8ByteLength,
} from "./validation";

const CATEGORY_META: { id: CalendarCategory; label: string }[] = [
  { id: "events", label: "事件（含重复实例）" },
  { id: "todo_plans", label: "待办计划" },
  { id: "todo_deadlines", label: "待办截止" },
];

const ALL_CATEGORY_KEY = "events,todo_plans,todo_deadlines";

export interface CalendarTabProps {
  start: string;
  end: string;
  selected: string;
  today: string;
  view: CalendarViewMode;
  zone: string;
  loaded: boolean;
  unavailableText: string;
  categories: CalendarCategory[];
  keyword: string;
  events: CalendarEventItem[];
  calendarTodos: Todo[];
  calendarPlans: TodoPlanProjection[];
  calendarOccurrences: TodoOccurrence[];
  time: TimeDisplay;
  controlsLocked: boolean;
  filterLocked: boolean;
  writeLocked: boolean;
  offline: boolean;
  onSelectDay: (day: string) => void;
  onNavigate: (direction: -1 | 1) => void;
  onGoToday: () => void;
  onSwitchView: (view: CalendarViewMode) => void;
  onDateInvalid: (message: string) => void;
  onApplyFilter: (categories: CalendarCategory[], keyword: string) => void;
  onOpenEvent: (event: CalendarEventItem) => void;
  onOpenTodo: (id: string) => void;
  onOpenOccurrence: (item: TodoOccurrence) => void;
  onNewEvent: () => void;
  onManageSeries: () => void;
  onDateInputFocusChange?: (focused: boolean) => void;
}

function todoDeadlineDay(todo: Todo, time: TimeDisplay): string | null {
  const d = todo.deadline;
  if (!d) return null;
  return d.type === "date" ? d.date : time.parts(d.at).date;
}

function todoStatusBadge(todo: Todo): string {
  return (
    (todo.source ? "↻ " : "") +
    (todo.skipped ? "↷ 已跳过" : todo.completed ? "☑ 已完成" : "☐ 待办")
  );
}

function todoDeadlineLabel(todo: Todo, time: TimeDisplay, zone: string): string {
  const d = todo.deadline;
  if (!d) return "无截止信息";
  if (d.type === "date") return `截止 ${d.date}（包含当天）`;
  const local = time.parts(d.at);
  return `截止 ${local.date} ${local.time} · ${zone}`;
}

function todoPlanLabel(
  todo: TodoPlanProjection,
  time: TimeDisplay,
  zone: string,
): string {
  const plan = todo.execution_plan ?? todo.plan;
  if (!plan) return "未安排";
  if (plan.date) {
    return (
      `计划 ${plan.date} 全天` +
      (todo.extra_plans?.length ? ` · 另有 ${todo.extra_plans.length} 个时段` : "")
    );
  }
  const slotSuffix = todo.execution_plan
    ? ` · 时段 ${(todo.plan_index ?? 0) + 1}`
    : todo.extra_plans?.length
      ? ` · 共 ${todo.extra_plans.length + 1} 个时段`
      : "";
  return `计划 ${time.slotLabel(plan, true)} · ${zone}${slotSuffix}`;
}

export function CalendarTab({
  start,
  end,
  selected,
  today,
  view,
  zone,
  loaded,
  unavailableText,
  categories,
  keyword,
  events,
  calendarTodos,
  calendarPlans,
  calendarOccurrences,
  time,
  controlsLocked,
  filterLocked,
  writeLocked,
  offline,
  onSelectDay,
  onNavigate,
  onGoToday,
  onSwitchView,
  onDateInvalid,
  onApplyFilter,
  onOpenEvent,
  onOpenTodo,
  onOpenOccurrence,
  onNewEvent,
  onManageSeries,
  onDateInputFocusChange,
}: CalendarTabProps) {
  const [optionsOpen, setOptionsOpen] = useState(false);
  const [draftCategories, setDraftCategories] =
    useState<CalendarCategory[]>(categories);
  const [draftKeyword, setDraftKeyword] = useState(keyword);
  const [prevPropCategories, setPrevPropCategories] = useState(categories);
  const [prevPropKeyword, setPrevPropKeyword] = useState(keyword);
  const [dateInput, setDateInput] = useState(selected);
  const [prevSelected, setPrevSelected] = useState(selected);
  const [keywordError, setKeywordError] = useState("");
  const scrollRef = useRef<HTMLDivElement>(null);
  const prevRevealKeyRef = useRef("");

  if (prevPropCategories !== categories) {
    setPrevPropCategories(categories);
    setDraftCategories(categories);
  }
  if (prevPropKeyword !== keyword) {
    setPrevPropKeyword(keyword);
    setDraftKeyword(keyword);
  }
  if (prevSelected !== selected) {
    setPrevSelected(selected);
    setDateInput(selected);
  }

  useEffect(() => {
    if (view !== "week") {
      prevRevealKeyRef.current = "";
      return;
    }
    const key = `${start}|${selected}`;
    if (prevRevealKeyRef.current === key) return;
    prevRevealKeyRef.current = key;
    const scroll = scrollRef.current;
    if (!scroll || scroll.scrollWidth <= scroll.clientWidth) return;
    const cell = scroll.querySelector<HTMLElement>(
      `[data-week-day="${selected}"]`,
    );
    if (!cell) return;
    const left =
      cell.getBoundingClientRect().left - scroll.getBoundingClientRect().left;
    if (left < 0 || left + cell.offsetWidth > scroll.clientWidth) {
      const target =
        scroll.scrollLeft + left - (scroll.clientWidth - cell.offsetWidth) / 2;
      scroll.scrollTo({ left: Math.max(0, target), behavior: "smooth" });
    }
  }, [view, start, selected]);

  const lastDate = addDays(end, -1);
  const periodTitle =
    view === "month"
      ? `${Number(selected.slice(0, 4))} 年 ${Number(selected.slice(5, 7))} 月`
      : `${start} 至 ${start.slice(0, 4) === lastDate.slice(0, 4) ? lastDate.slice(5) : lastDate}`;

  const categoriesKey = categories.join(",");
  const trimmedKeyword = trimUnicodeWhitespace(keyword);
  const filterActive =
    trimmedKeyword.length > 0 || categoriesKey !== ALL_CATEGORY_KEY;

  const categorySummary =
    categories.length === 0
      ? "未选择类别"
      : categories
          .map((cat) => {
            if (cat === "events") return "事件（含重复）";
            if (cat === "todo_plans") return "待办计划";
            return "待办截止";
          })
          .join("、");

  const filterStateText =
    `日历筛选：${start} 至 ${lastDate} · ${categorySummary} · ` +
    (trimmedKeyword ? `关键词「${trimmedKeyword}」` : "未限定关键词") +
    ` · ${zone}`;

  const days: string[] = [];
  for (let d = start; d < end; d = addDays(d, 1)) {
    days.push(d);
  }

  const eventsByDay = new Map<string, CalendarEventItem[]>();
  const plansByDay = new Map<string, TodoPlanProjection[]>();
  const dueByDay = new Map<string, Todo[]>();
  const occByDay = new Map<string, TodoOccurrence[]>();

  if (loaded) {
    for (const day of days) {
      eventsByDay.set(
        day,
        events.filter((e) => time.coversDay(e.data.time, day)),
      );
      plansByDay.set(
        day,
        calendarPlans.filter((t) =>
          time.coversDay(t.execution_plan ?? t.plan!, day),
        ),
      );
      dueByDay.set(
        day,
        calendarTodos.filter((t) => todoDeadlineDay(t, time) === day),
      );
      occByDay.set(
        day,
        calendarOccurrences.filter((item) => item.nominal_date === day),
      );
    }
  }

  const totalLoadedItems =
    events.length +
    calendarPlans.length +
    calendarTodos.length +
    calendarOccurrences.length;

  const agendaEvents = loaded
    ? events.filter((e) => time.coversDay(e.data.time, selected))
    : [];
  const agendaPlans = loaded
    ? calendarPlans.filter((t) =>
        time.coversDay(t.execution_plan ?? t.plan!, selected),
      )
    : [];
  const agendaTodos = loaded
    ? calendarTodos.filter((t) => todoDeadlineDay(t, time) === selected)
    : [];
  const agendaOccurrences = loaded
    ? calendarOccurrences.filter((item) => item.nominal_date === selected)
    : [];
  const agendaTotal =
    agendaEvents.length +
    agendaPlans.length +
    agendaTodos.length +
    agendaOccurrences.length;

  const commitDateInput = () => {
    if (!dateInput || !isValidCalendarDate(dateInput)) {
      setDateInput(selected);
      onDateInvalid("页面支持 1900–9998 年，已恢复原日期。");
      return;
    }
    if (dateInput !== selected) {
      onSelectDay(dateInput);
    }
  };

  const toggleDraftCategory = (category: CalendarCategory) => {
    setDraftCategories((prev) =>
      prev.includes(category)
        ? prev.filter((item) => item !== category)
        : CATEGORY_META.map((m) => m.id).filter(
            (id) => id === category || prev.includes(id),
          ),
    );
  };

  const handleFilterSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (filterLocked) return;
    if (utf8ByteLength(draftKeyword) > 256) {
      setKeywordError("关键词最多 256 UTF-8 字节，请缩短后重试。");
      return;
    }
    setKeywordError("");
    onApplyFilter(draftCategories, draftKeyword);
  };

  const handleClearKeyword = () => {
    setDraftKeyword("");
    setKeywordError("");
    onApplyFilter(draftCategories, "");
  };

  const renderEventChip = (event: CalendarEventItem) => {
    const t = event.data.time;
    const isAllDay = t.type === "all_day" || t.type === "date";
    const isCrossDay =
      t.type === "timed" &&
      time.parts(t.start_at).date !== time.parts(t.end_at).date;
    const isMilestone = t.type === "date" || t.type === "instant";
    return (
      <button
        key={event.series_id ? `${event.series_id}:${event.position}` : event.id}
        type="button"
        onClick={() => onOpenEvent(event)}
        title={`${time.timeLabel(event, true)} · ${event.data.title}`}
        className={cn(
          "block w-full cursor-pointer truncate rounded-md border px-1.5 py-0.5 text-left text-[11px] leading-snug transition-colors",
          "focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring",
          isMilestone
            ? "border-warning/35 bg-warning-soft/80 text-[#f5d8a8] hover:border-warning/60"
            : isAllDay
              ? "border-accent/35 bg-accent-soft/90 text-[#d4daff] hover:border-accent/60"
              : isCrossDay
                ? "border-success/35 bg-success-soft/80 text-[#b9f1dc] hover:border-success/60"
                : "border-line bg-elevated text-ink hover:border-line-strong hover:bg-surface-hover",
        )}
      >
        {event.series_id ? "↻ " : ""}
        {event.exception ? "★ " : ""}
        {time.timeLabel(event)} · {event.data.title}
      </button>
    );
  };

  const renderPlanChip = (todo: TodoPlanProjection) => {
    const slot = todo.execution_plan ?? todo.plan!;
    const suffix = todo.execution_plan
      ? ` #${(todo.plan_index ?? 0) + 1}`
      : todo.extra_plans?.length
        ? ` (${todo.extra_plans.length + 1})`
        : "";
    return (
      <button
        key={`plan:${todo.id}:${todo.plan_index ?? 0}`}
        type="button"
        onClick={() => onOpenTodo(todo.id)}
        title={`待办计划 · ${todo.title}`}
        className={cn(
          "block w-full cursor-pointer truncate rounded-md border border-dashed px-1.5 py-0.5 text-left text-[11px] leading-snug transition-colors",
          "focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring",
          todo.completed
            ? "border-line-subtle bg-input/70 text-ink-muted line-through hover:border-line"
            : "border-success/40 bg-success-soft/45 text-[#b9f1dc] hover:border-success/70",
        )}
      >
        计划{suffix} · {todoStatusBadge(todo)} · {time.slotLabel(slot)} ·{" "}
        {todo.title}
      </button>
    );
  };

  const renderTodoChip = (todo: Todo) => {
    const deadlineText =
      todo.deadline?.type === "instant"
        ? `${time.parts(todo.deadline.at).time.slice(0, 5)} 截止 · `
        : "";
    return (
      <button
        key={`due:${todo.id}`}
        type="button"
        onClick={() => onOpenTodo(todo.id)}
        title={`待办截止 · ${todo.title}`}
        className={cn(
          "block w-full cursor-pointer truncate rounded-md border px-1.5 py-0.5 text-left text-[11px] leading-snug transition-colors",
          "focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring",
          todo.completed
            ? "border-line-subtle bg-input/70 text-ink-muted line-through hover:border-line"
            : "border-danger/35 bg-danger-soft/65 text-[#f7c5cf] hover:border-danger/60",
        )}
      >
        截止 · {todoStatusBadge(todo)} · {deadlineText}
        {todo.title}
      </button>
    );
  };

  const renderOccurrenceChip = (item: TodoOccurrence) => (
    <button
      key={`occ:${item.todo_id}`}
      type="button"
      onClick={() => onOpenOccurrence(item)}
      title={`重复待办（未生成） · ${item.title}`}
      className="block w-full cursor-pointer truncate rounded-md border border-dashed border-accent/40 bg-accent-soft/40 px-1.5 py-0.5 text-left text-[11px] leading-snug text-[#c9d1ff] transition-colors hover:border-accent/70 focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring"
    >
      ↻ 待办 · {item.title}
    </button>
  );

  return (
    <div className="space-y-4">
      {/* Toolbar */}
      <Card className="p-3 sm:p-4">
        <div className="flex flex-col gap-3 lg:flex-row lg:items-center lg:justify-between">
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="mr-1 min-w-[110px] text-base font-semibold tracking-tight text-ink tabular-nums sm:text-lg">
              {periodTitle}
            </h2>
            <div className="inline-flex items-center gap-1 rounded-lg border border-line-subtle bg-input p-0.5">
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label="上一周期"
                disabled={controlsLocked}
                onClick={() => onNavigate(-1)}
              >
                <ChevronLeft />
              </Button>
              <Button
                variant="ghost"
                size="sm"
                disabled={controlsLocked}
                onClick={onGoToday}
                className="h-7 px-2.5 text-xs"
              >
                今天
              </Button>
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label="下一周期"
                disabled={controlsLocked}
                onClick={() => onNavigate(1)}
              >
                <ChevronRight />
              </Button>
            </div>

            <div className="flex items-center gap-2">
              <label htmlFor="calendar-selected-date" className="sr-only">
                选择日期
              </label>
              <input
                id="calendar-selected-date"
                type="date"
                min="1900-01-01"
                max="9998-12-31"
                required
                disabled={controlsLocked}
                value={dateInput}
                onFocus={() => onDateInputFocusChange?.(true)}
                onBlur={() => {
                  onDateInputFocusChange?.(false);
                  commitDateInput();
                }}
                onChange={(e) => {
                  const next = e.target.value;
                  setDateInput(next);
                  if (isValidCalendarDate(next)) {
                    onSelectDay(next);
                  }
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    commitDateInput();
                  }
                }}
                className="h-8 rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums transition-colors hover:border-line-strong focus-visible:border-accent focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-ring/45 disabled:opacity-45"
              />
              <div
                role="group"
                aria-label="日历视图"
                className="inline-flex items-center rounded-lg border border-line-subtle bg-input p-0.5"
              >
                <button
                  type="button"
                  disabled={controlsLocked}
                  aria-pressed={view === "month"}
                  onClick={() => onSwitchView("month")}
                  className={cn(
                    "cursor-pointer rounded-md px-2.5 py-1 text-xs font-medium transition-colors disabled:opacity-45",
                    view === "month"
                      ? "bg-elevated text-ink shadow-sm"
                      : "text-ink-secondary hover:text-ink",
                  )}
                >
                  月
                </button>
                <button
                  type="button"
                  disabled={controlsLocked}
                  aria-pressed={view === "week"}
                  onClick={() => onSwitchView("week")}
                  className={cn(
                    "cursor-pointer rounded-md px-2.5 py-1 text-xs font-medium transition-colors disabled:opacity-45",
                    view === "week"
                      ? "bg-elevated text-ink shadow-sm"
                      : "text-ink-secondary hover:text-ink",
                  )}
                >
                  周
                </button>
              </div>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant={filterActive ? "subtle" : "outline"}
              size="sm"
              aria-expanded={optionsOpen}
              aria-controls="calendar-options-panel"
              onClick={() => setOptionsOpen((prev) => !prev)}
            >
              <Filter />
              <span>{filterActive ? "筛选中" : "筛选"}</span>
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={filterLocked}
              onClick={onManageSeries}
            >
              <Repeat />
              <span>重复事件</span>
            </Button>
            <Button
              variant="primary"
              size="sm"
              disabled={writeLocked || offline}
              onClick={onNewEvent}
            >
              <Plus />
              <span>新建事件</span>
            </Button>
          </div>
        </div>

        {/* Collapsible filter panel */}
        {optionsOpen ? (
          <form
            id="calendar-options-panel"
            aria-label="日历范围筛选"
            onSubmit={handleFilterSubmit}
            className="mt-4 space-y-3 border-t border-line-subtle pt-4"
          >
            <fieldset className="space-y-2">
              <legend className="text-xs font-medium text-ink-secondary">
                日历信息类别（可组合）
              </legend>
              <div className="flex flex-wrap gap-3">
                {CATEGORY_META.map((cat) => {
                  const checked = draftCategories.includes(cat.id);
                  return (
                    <label
                      key={cat.id}
                      className="inline-flex cursor-pointer items-center gap-2 rounded-lg border border-line-subtle bg-input px-2.5 py-1.5 text-xs text-ink transition-colors hover:border-line-strong"
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={filterLocked}
                        onChange={() => toggleDraftCategory(cat.id)}
                        className="size-3.5 rounded accent-[#8b95ff]"
                      />
                      <span>{cat.label}</span>
                    </label>
                  );
                })}
              </div>
            </fieldset>

            <div className="flex flex-col gap-2 sm:flex-row sm:items-center">
              <label htmlFor="calendar-keyword-input" className="sr-only">
                当前范围关键词
              </label>
              <Input
                id="calendar-keyword-input"
                type="search"
                maxLength={256}
                disabled={filterLocked}
                value={draftKeyword}
                placeholder="事件文字（标题/描述/地点）或待办标题"
                leadingIcon={<Search />}
                onChange={(e) => {
                  setDraftKeyword(e.target.value);
                  if (keywordError) setKeywordError("");
                }}
                className="sm:max-w-sm"
              />
              <div className="flex items-center gap-2">
                <Button type="submit" variant="primary" size="sm" disabled={filterLocked}>
                  应用筛选
                </Button>
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  disabled={filterLocked}
                  onClick={handleClearKeyword}
                >
                  <X />
                  <span>清除查找</span>
                </Button>
              </div>
            </div>

            {keywordError ? (
              <p role="alert" className="text-xs text-danger">
                {keywordError}
              </p>
            ) : null}

            <p className="text-[11px] leading-relaxed text-ink-muted">
              事件查标题、描述和地点；待办查标题。按字面查找，最多 256 UTF-8
              字节。关键词不会持久化。
            </p>
            <p
              aria-live="polite"
              className="rounded-lg border border-line-subtle bg-input/70 px-3 py-2 text-xs text-ink-secondary tabular-nums"
            >
              {filterStateText}
            </p>
          </form>
        ) : (
          <p
            aria-live="polite"
            className="mt-2.5 truncate text-[11px] text-ink-muted tabular-nums"
          >
            {filterStateText}
          </p>
        )}
      </Card>

      {/* Main split layout: grid + agenda */}
      <div className="grid grid-cols-1 items-start gap-4 xl:grid-cols-[minmax(0,1fr)_320px]">
        <Card className="min-w-0 overflow-hidden p-2 sm:p-3">
          {view === "month" ? (
            <div className="space-y-1">
              <div className="hub-month-grid border-b border-line-subtle pb-1.5">
                {WEEKDAY_LABELS.map((label) => (
                  <div
                    key={label}
                    className="py-1 text-center text-[11px] font-medium text-ink-muted"
                  >
                    周{label}
                  </div>
                ))}
              </div>
              <div className="hub-month-grid divide-x divide-y divide-line-subtle/60 border-b border-l border-line-subtle/60">
                {days.map((day) => {
                  const isSelected = day === selected;
                  const isToday = day === today;
                  const isOutside = day.slice(0, 7) !== selected.slice(0, 7);
                  const dEvents = eventsByDay.get(day) ?? [];
                  const dPlans = plansByDay.get(day) ?? [];
                  const dDue = dueByDay.get(day) ?? [];
                  const dOcc = occByDay.get(day) ?? [];
                  const count =
                    dEvents.length + dPlans.length + dDue.length + dOcc.length;

                  return (
                    <div
                      key={day}
                      className={cn(
                        "flex min-h-[78px] min-w-0 flex-col gap-1 p-1 transition-colors sm:min-h-[104px] sm:p-1.5",
                        isOutside && "bg-canvas/55",
                        isSelected && "bg-accent-soft/35 ring-1 ring-inset ring-accent/55",
                      )}
                    >
                      <div className="flex items-center justify-between gap-1">
                        <button
                          type="button"
                          data-date={day}
                          aria-pressed={isSelected}
                          aria-current={isToday ? "date" : undefined}
                          aria-label={count ? `${day}，${count} 项` : day}
                          onClick={() => onSelectDay(day)}
                          className={cn(
                            "inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-xs font-medium tabular-nums transition-colors",
                            "focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring",
                            isToday
                              ? "bg-accent font-semibold text-accent-ink"
                              : isSelected
                                ? "bg-elevated text-ink"
                                : isOutside
                                  ? "text-ink-muted hover:bg-surface-hover hover:text-ink-secondary"
                                  : "text-ink-secondary hover:bg-surface-hover hover:text-ink",
                          )}
                        >
                          {Number(day.slice(-2))}
                        </button>
                        {count > 0 ? (
                          <span
                            aria-hidden="true"
                            className="truncate text-[10px] font-medium text-ink-muted tabular-nums"
                          >
                            {count} 项
                          </span>
                        ) : null}
                      </div>

                      {count > 0 ? (
                        <div className="hidden min-w-0 flex-col gap-1 sm:flex">
                          {dEvents.map(renderEventChip)}
                          {dPlans.map(renderPlanChip)}
                          {dDue.map(renderTodoChip)}
                          {dOcc.map(renderOccurrenceChip)}
                        </div>
                      ) : null}
                      {count > 0 ? (
                        <div className="flex flex-wrap gap-1 pt-0.5 sm:hidden">
                          {dEvents.length > 0 ? (
                            <span className="size-1.5 rounded-full bg-accent" />
                          ) : null}
                          {dPlans.length > 0 ? (
                            <span className="size-1.5 rounded-full bg-success" />
                          ) : null}
                          {dDue.length > 0 ? (
                            <span className="size-1.5 rounded-full bg-danger" />
                          ) : null}
                          {dOcc.length > 0 ? (
                            <span className="size-1.5 rounded-full bg-warning" />
                          ) : null}
                        </div>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            </div>
          ) : (
            <div
              ref={scrollRef}
              role="region"
              aria-label="周视图，可横向滚动"
              tabIndex={0}
              className="overflow-x-auto pb-1 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
            >
              <div className="hub-week-grid">
                {days.map((day, index) => {
                  const isSelected = day === selected;
                  const isToday = day === today;
                  const dEvents = eventsByDay.get(day) ?? [];
                  const dPlans = plansByDay.get(day) ?? [];
                  const dDue = dueByDay.get(day) ?? [];
                  const dOcc = occByDay.get(day) ?? [];
                  return (
                    <div
                      key={day}
                      data-week-day={day}
                      className={cn(
                        "flex min-h-[220px] min-w-0 flex-col gap-1.5 rounded-xl border p-2 transition-colors",
                        isSelected
                          ? "border-accent/60 bg-accent-soft/25"
                          : "border-line-subtle bg-input/45",
                      )}
                    >
                      <div className="flex items-center justify-between gap-1 border-b border-line-subtle/70 pb-1.5">
                        <span className="text-[11px] font-medium text-ink-muted">
                          周{WEEKDAY_LABELS[index]}
                        </span>
                        <button
                          type="button"
                          data-date={day}
                          aria-pressed={isSelected}
                          aria-current={isToday ? "date" : undefined}
                          aria-label={day}
                          onClick={() => onSelectDay(day)}
                          className={cn(
                            "inline-flex size-6 cursor-pointer items-center justify-center rounded-md text-xs font-medium tabular-nums transition-colors",
                            "focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring",
                            isToday
                              ? "bg-accent font-semibold text-accent-ink"
                              : isSelected
                                ? "bg-elevated text-ink"
                                : "text-ink-secondary hover:bg-surface-hover hover:text-ink",
                          )}
                        >
                          {Number(day.slice(-2))}
                        </button>
                      </div>

                      <div className="flex min-w-0 flex-col gap-1">
                        {dEvents.map(renderEventChip)}
                        {dPlans.length > 0 ? (
                          <p className="mt-1 text-[10px] font-medium tracking-wider text-ink-muted">
                            执行计划
                          </p>
                        ) : null}
                        {dPlans.map(renderPlanChip)}
                        {dDue.length > 0 || dOcc.length > 0 ? (
                          <p className="mt-1 text-[10px] font-medium tracking-wider text-ink-muted">
                            到期待办
                          </p>
                        ) : null}
                        {dDue.map(renderTodoChip)}
                        {dOcc.map(renderOccurrenceChip)}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {loaded && totalLoadedItems === 0 ? (
            <div className="mt-3">
              <EmptyState
                title="当前范围和筛选没有结果"
                description="可调整日期范围、勾选更多类别或清除关键词查找。"
                action={
                  filterActive ? (
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={filterLocked}
                      onClick={() => {
                        const all: CalendarCategory[] = [
                          "events",
                          "todo_plans",
                          "todo_deadlines",
                        ];
                        setDraftCategories(all);
                        setDraftKeyword("");
                        setKeywordError("");
                        onApplyFilter(all, "");
                      }}
                    >
                      重置筛选
                    </Button>
                  ) : undefined
                }
              />
            </div>
          ) : null}
        </Card>

        {/* Agenda Sidebar */}
        <Card aria-labelledby="calendar-agenda-title" className="min-w-0 p-4">
          <div className="border-b border-line-subtle pb-3">
            <p className="text-[11px] font-medium tracking-wider text-ink-muted">
              当日安排
            </p>
            <h3
              id="calendar-agenda-title"
              className="mt-0.5 text-lg font-semibold tracking-tight text-ink tabular-nums"
            >
              {Number(selected.slice(5, 7))} 月 {Number(selected.slice(8))} 日
            </h3>
            {loaded ? (
              <p className="mt-1 text-[11px] leading-relaxed text-ink-muted tabular-nums">
                {agendaEvents.length} 个事件 · {agendaTodos.length} 项待办截止 ·{" "}
                {agendaPlans.length} 项待办计划 · {agendaOccurrences.length}{" "}
                项未生成的重复待办 · {zone}
              </p>
            ) : null}
          </div>

          <div className="mt-3 space-y-2">
            {agendaEvents.map((event) => {
              const t = event.data.time;
              const isAllDay = t.type === "all_day" || t.type === "date";
              const isMilestone = t.type === "date" || t.type === "instant";
              return (
                <button
                  key={
                    event.series_id
                      ? `ag:${event.series_id}:${event.position}`
                      : `ag:${event.id}`
                  }
                  type="button"
                  onClick={() => onOpenEvent(event)}
                  className={cn(
                    "flex w-full cursor-pointer flex-col gap-1 rounded-xl border p-3 text-left transition-colors",
                    "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
                    isMilestone
                      ? "border-warning/35 bg-warning-soft/40 hover:border-warning/60"
                      : isAllDay
                        ? "border-accent/30 bg-accent-soft/45 hover:border-accent/55"
                        : "border-line-subtle bg-input/70 hover:border-line-strong hover:bg-surface-hover",
                  )}
                >
                  <div className="flex flex-wrap items-center justify-between gap-1.5">
                    <span className="text-[11px] font-medium text-ink-secondary tabular-nums">
                      {time.timeLabel(event, true)}
                    </span>
                    <div className="flex items-center gap-1">
                      {event.series_id ? (
                        <Badge variant="accent">重复</Badge>
                      ) : null}
                      {event.exception ? (
                        <Badge variant="warning">已改单次</Badge>
                      ) : null}
                    </div>
                  </div>
                  <p className="text-[13px] font-medium text-ink break-words">
                    {event.series_id ? "↻ " : ""}
                    {event.data.title}
                  </p>
                  {event.data.location ? (
                    <p className="text-xs text-ink-muted break-words">
                      {event.data.location}
                    </p>
                  ) : null}
                  {event.data.description ? (
                    <p className="line-clamp-2 text-xs text-ink-muted break-words">
                      {event.data.description}
                    </p>
                  ) : null}
                  {event.series_id && event.rule ? (
                    <p className="text-[11px] text-ink-secondary">
                      {ruleSummary(event.rule)}
                      {event.exception ? " · 已改单次" : ""}
                    </p>
                  ) : null}
                </button>
              );
            })}

            {agendaPlans.length > 0 ? (
              <p className="pt-2 text-[11px] font-medium tracking-wider text-ink-muted">
                待办计划 · 执行区间
              </p>
            ) : null}
            {agendaPlans.map((todo) => (
              <button
                key={`ag-plan:${todo.id}:${todo.plan_index ?? 0}`}
                type="button"
                onClick={() => onOpenTodo(todo.id)}
                className={cn(
                  "flex w-full cursor-pointer flex-col gap-1 rounded-xl border border-dashed p-3 text-left transition-colors",
                  "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
                  todo.completed
                    ? "border-line-subtle bg-input/40 opacity-70 hover:border-line"
                    : "border-success/35 bg-success-soft/35 hover:border-success/60",
                )}
              >
                <span className="text-[11px] text-ink-secondary tabular-nums">
                  待办{todoPlanLabel(todo, time, zone)}
                </span>
                <span
                  className={cn(
                    "text-[13px] font-medium text-ink break-words",
                    todo.completed && "line-through",
                  )}
                >
                  {todoStatusBadge(todo)} · {todo.title}
                </span>
              </button>
            ))}

            {agendaTodos.length > 0 ? (
              <p className="pt-2 text-[11px] font-medium tracking-wider text-ink-muted">
                到期待办 · 截止点
              </p>
            ) : null}
            {agendaTodos.map((todo) => (
              <button
                key={`ag-due:${todo.id}`}
                type="button"
                onClick={() => onOpenTodo(todo.id)}
                className={cn(
                  "flex w-full cursor-pointer flex-col gap-1 rounded-xl border p-3 text-left transition-colors",
                  "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
                  todo.completed
                    ? "border-line-subtle bg-input/40 opacity-70 hover:border-line"
                    : "border-danger/35 bg-danger-soft/35 hover:border-danger/60",
                )}
              >
                <span className="text-[11px] text-ink-secondary tabular-nums">
                  待办{todoDeadlineLabel(todo, time, zone)}
                </span>
                <span
                  className={cn(
                    "text-[13px] font-medium text-ink break-words",
                    todo.completed && "line-through",
                  )}
                >
                  {todoStatusBadge(todo)} · {todo.title}
                </span>
              </button>
            ))}

            {agendaOccurrences.length > 0 ? (
              <p className="pt-2 text-[11px] font-medium tracking-wider text-ink-muted">
                重复待办 · 尚未生成独立记录
              </p>
            ) : null}
            {agendaOccurrences.map((item) => (
              <button
                key={`ag-occ:${item.todo_id}`}
                type="button"
                onClick={() => onOpenOccurrence(item)}
                className="flex w-full cursor-pointer flex-col gap-1 rounded-xl border border-dashed border-accent/40 bg-accent-soft/30 p-3 text-left transition-colors hover:border-accent/70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
              >
                <span className="text-[13px] font-medium text-ink break-words">
                  ↻ 未生成 · {item.title}
                </span>
                <span className="text-[11px] text-ink-secondary tabular-nums">
                  发生日期 {item.nominal_date} · 打开后可建立、完成或跳过这一次
                </span>
              </button>
            ))}

            {agendaTotal === 0 ? (
              <p className="rounded-xl border border-dashed border-line-subtle bg-input/40 px-4 py-6 text-center text-xs text-ink-muted">
                {loaded ? "这一天还没有安排，留点空白也很好。" : unavailableText}
              </p>
            ) : null}
          </div>
        </Card>
      </div>
    </div>
  );
}
