import { AlertTriangle, RotateCw, Trash2 } from "lucide-react";
import { useId, useState, type FormEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { StatusBanner } from "@/components/ui/toast";
import type { WorkspaceIO } from "@/core/types";
import { cn } from "@/lib/utils";
import {
  addDays,
  advanceClockMinutes,
  clockToMinutes,
  combineDateClock,
  daySpan,
  resolveLocalTime,
  splitLocalForClock,
  type TimeDisplay,
} from "./dates";
import {
  buildIntervalOptions,
  canSaveInterval,
  ruleSummary,
  syncWeeklyAnchorDate,
  toggleWeeklyDay,
  WEEKDAY_LABELS,
} from "./recurrence";
import type {
  CalendarEventItem,
  EventDraftState,
  EventTime,
  RecurrenceFrequency,
  RecurrenceRule,
} from "./types";
import { timeErrorMessage, timeFailure, utf8ByteLength } from "./validation";

const LOCATION_LIMIT = 1024;
const DESCRIPTION_LIMIT = 8192;

export function createInitialEventDraft({
  editing,
  selectedDate,
  calendarZone,
  time,
}: {
  editing: CalendarEventItem | null;
  selectedDate: string;
  calendarZone: string;
  time: TimeDisplay;
}): EventDraftState {
  const t = editing?.data.time;
  const isMilestone = t?.type === "instant" || t?.type === "date";
  const activityAllDay = t?.type === "all_day";
  const milestoneAllDay = t?.type !== "instant";
  // A weekly series keeps the wall-clock timezone it was authored in.
  const zone =
    editing?.scope === "series" && t && "time_zone" in t && t.time_zone
      ? t.time_zone
      : calendarZone;

  const startDay =
    (t && "date" in t ? t.date : null) ||
    (t && "start_date" in t ? t.start_date : null) ||
    (t && "time_zone" in t
      ? time.parts(t.type === "timed" ? t.start_at : t.at, zone).date
      : selectedDate);

  const lastDay =
    t?.type === "all_day"
      ? addDays(t.end_date, -1)
      : t?.type === "timed"
        ? time.parts(t.end_at, zone).date
        : startDay;

  const startLocal =
    t && "time_zone" in t
      ? time.localInput(t.type === "timed" ? t.start_at : t.at, zone)
      : `${startDay}T09:00:00`;
  const endLocal =
    t?.type === "timed" ? time.localInput(t.end_at, zone) : `${lastDay}T10:00:00`;

  const startSplit = splitLocalForClock(startLocal);
  const endSplit = splitLocalForClock(endLocal);

  const rule = editing?.rule;
  const repeatFrequency = rule?.frequency ?? "none";
  const weekdays =
    repeatFrequency === "weekly" && rule?.weekdays.length
      ? [...rule.weekdays]
      : [];

  return {
    editing,
    createId: `event-${crypto.randomUUID()}`,
    title: editing?.data.title ?? "",
    location: editing?.data.location ?? "",
    description: editing?.data.description ?? "",
    kind: isMilestone ? "milestone" : "timed",
    activityAllDay,
    milestoneAllDay,
    zone,
    startDate: startDay,
    lastDate: lastDay,
    explicitEnd: lastDay !== startDay,
    autoDuration: editing ? 0 : 60,
    startClock: startSplit.clock || "09:00",
    endClock: endSplit.clock || "10:00",
    startHasSeconds: startSplit.hasSeconds,
    endHasSeconds: endSplit.hasSeconds,
    startChoice: null,
    endChoice: null,
    originalStart:
      t && "time_zone" in t
        ? {
            local: startLocal,
            zone,
            at: t.type === "timed" ? t.start_at : t.at,
          }
        : null,
    originalEnd:
      t?.type === "timed"
        ? { local: endLocal, zone, at: t.end_at }
        : null,
    repeatFrequency,
    repeatInterval: String(rule?.interval ?? 1),
    repeatEnding: rule?.ending.type ?? "never",
    repeatCount: String(rule?.ending.type === "count" ? rule.ending.count : 10),
    repeatUntil:
      rule?.ending.type === "until" ? rule.ending.date : selectedDate,
    repeatWeekdays: weekdays,
    weeklyAnchor: startDay,
    weeklySuggested: weekdays.length === 0,
    repeatOptionsOpen: Boolean(
      rule && (rule.interval !== 1 || rule.ending.type !== "never"),
    ),
  };
}

function preserveLineEndings(
  currentValue: string,
  originalValue: string | null | undefined,
): string {
  if (
    originalValue !== null &&
    originalValue !== undefined &&
    originalValue.replace(/\r\n?/g, "\n") === currentValue
  ) {
    return originalValue;
  }
  return currentValue;
}

export interface EventEditorDialogProps {
  open: boolean;
  draft: EventDraftState;
  calendarZone: string;
  io: WorkspaceIO;
  time: TimeDisplay;
  busy: boolean;
  isPendingWrite: boolean;
  offline: boolean;
  conflictVisible: boolean;
  externalError: string | null;
  onDraftChange: (next: EventDraftState) => void;
  onClose: () => void;
  onCommit: (
    path: string,
    method: "POST" | "PUT" | "DELETE",
    body: Record<string, unknown>,
  ) => void;
  onRetryPending: () => void;
  onReload: (editing: CalendarEventItem) => void;
  onChangeScope: (
    editing: CalendarEventItem,
    scope: "instance" | "series",
  ) => Promise<void>;
  onSwitchToTodo: (draft: EventDraftState) => void;
  onSetPreparing: (preparing: boolean) => void;
}

export function EventEditorDialog({
  open,
  draft,
  calendarZone,
  io,
  busy,
  isPendingWrite,
  offline,
  conflictVisible,
  externalError,
  onDraftChange,
  onClose,
  onCommit,
  onRetryPending,
  onReload,
  onChangeScope,
  onSwitchToTodo,
  onSetPreparing,
}: EventEditorDialogProps) {
  const titleId = useId();
  const [localError, setLocalError] = useState("");
  const [deleteOpen, setDeleteOpen] = useState(false);

  const editing = draft.editing;
  const isSeriesEdit = editing?.scope === "series";
  const isInstanceEdit = Boolean(editing?.series_id && !isSeriesEdit);
  const scheduleLocked = Boolean(
    isSeriesEdit && editing?.exceptions && editing.exceptions.length > 0,
  );
  const isMilestone = draft.kind === "milestone";
  const allDay = isMilestone ? draft.milestoneAllDay : draft.activityAllDay;
  const timed = !allDay;
  const repeated = draft.repeatFrequency !== "none";
  const showRepeatConfig = repeated && !isInstanceEdit;

  const formLocked = busy || isPendingWrite;
  const scheduleDisabled = formLocked || scheduleLocked;
  const repeatDisabled =
    formLocked || (Boolean(editing) && (!isSeriesEdit || scheduleLocked));

  const locationBytes = utf8ByteLength(
    preserveLineEndings(draft.location, editing?.data.location),
  );
  const descriptionBytes = utf8ByteLength(
    preserveLineEndings(draft.description, editing?.data.description),
  );
  const locationOver = locationBytes > LOCATION_LIMIT;
  const descriptionOver = descriptionBytes > DESCRIPTION_LIMIT;

  const patch = (partial: Partial<EventDraftState>) => {
    onDraftChange({ ...draft, ...partial });
  };

  const buildRule = (): RecurrenceRule => {
    const ending =
      draft.repeatEnding === "count"
        ? { type: "count" as const, count: Number(draft.repeatCount) }
        : draft.repeatEnding === "until"
          ? { type: "until" as const, date: draft.repeatUntil }
          : { type: "never" as const };
    return {
      frequency: draft.repeatFrequency as RecurrenceFrequency,
      interval: Number(draft.repeatInterval),
      ending,
      weekdays:
        draft.repeatFrequency === "weekly" ? [...draft.repeatWeekdays] : [],
    };
  };

  const currentRuleSummary = repeated
    ? ruleSummary(isInstanceEdit ? editing?.rule : buildRule())
    : "";

  const writePath = !editing?.series_id
    ? editing
      ? `/events/${editing.id}`
      : "/events"
    : `/event-series/${editing.series_id}${isSeriesEdit ? "" : `/instances/${editing.position}`}`;

  const handleStartDateChange = (nextDate: string) => {
    let nextLast = draft.lastDate;
    if (nextDate && draft.startDate && draft.lastDate && draft.lastDate >= draft.startDate) {
      const span = daySpan(draft.startDate, draft.lastDate);
      nextLast = addDays(nextDate, span);
    } else if (!draft.explicitEnd) {
      nextLast = nextDate;
    }
    const anchorResult = syncWeeklyAnchorDate({
      newDate: nextDate,
      isWeekly: draft.repeatFrequency === "weekly" && !repeatDisabled,
      suggested: draft.weeklySuggested,
      currentDays: draft.repeatWeekdays,
    });
    let alignedStart = nextDate;
    let alignedLast = nextLast;
    if (draft.repeatFrequency === "weekly" && !repeatDisabled && anchorResult.alignedDate) {
      const delta = daySpan(nextDate, anchorResult.alignedDate);
      alignedStart = anchorResult.alignedDate;
      alignedLast = addDays(nextLast, delta);
    }
    patch({
      startDate: alignedStart,
      lastDate: alignedLast,
      weeklyAnchor: anchorResult.anchor,
      weeklySuggested: anchorResult.suggested,
      repeatWeekdays: anchorResult.weekdays,
      startChoice: null,
      endChoice: null,
      repeatUntil:
        draft.repeatEnding === "until" && draft.repeatUntil < alignedStart
          ? alignedStart
          : draft.repeatUntil,
    });
  };

  const handleStartClockChange = (nextStartClock: string) => {
    let nextEndClock = draft.endClock;
    let nextLastDate = draft.lastDate;
    let nextExplicitEnd = draft.explicitEnd;
    if (draft.autoDuration && nextStartClock && draft.startDate) {
      nextEndClock = advanceClockMinutes(
        draft.startDate,
        nextStartClock,
        draft.autoDuration,
      );
    }
    if (!draft.explicitEnd && draft.startDate && nextStartClock && nextEndClock) {
      const sMin = clockToMinutes(nextStartClock);
      const eMin = clockToMinutes(nextEndClock);
      const overnight = sMin !== null && eMin !== null && eMin < sMin;
      nextLastDate = overnight ? addDays(draft.startDate, 1) : draft.startDate;
      nextExplicitEnd = overnight;
    }
    patch({
      startClock: nextStartClock,
      endClock: nextEndClock,
      lastDate: nextLastDate,
      explicitEnd: nextExplicitEnd,
      startChoice: null,
      endChoice: null,
    });
  };

  const handleEndClockChange = (nextEndClock: string) => {
    let nextLastDate = draft.lastDate;
    let nextExplicitEnd = draft.explicitEnd;
    if (!draft.explicitEnd && draft.startDate && draft.startClock && nextEndClock) {
      const sMin = clockToMinutes(draft.startClock);
      const eMin = clockToMinutes(nextEndClock);
      const overnight = sMin !== null && eMin !== null && eMin < sMin;
      nextLastDate = overnight ? addDays(draft.startDate, 1) : draft.startDate;
      nextExplicitEnd = overnight;
    }
    patch({
      autoDuration: 0,
      endClock: nextEndClock,
      lastDate: nextLastDate,
      explicitEnd: nextExplicitEnd,
      endChoice: null,
    });
  };

  const handleToggleCrossDay = () => {
    const nextOpen = !draft.explicitEnd;
    patch({
      explicitEnd: nextOpen,
      autoDuration: 0,
      lastDate: draft.startDate,
      endChoice: null,
    });
  };

  const handleRepeatFrequencyChange = (nextFreq: "none" | RecurrenceFrequency) => {
    const anchor = draft.startDate;
    const weekdaySync = syncWeeklyAnchorDate({
      newDate: anchor,
      isWeekly: nextFreq === "weekly",
      suggested: true,
      currentDays: [],
    });
    patch({
      repeatFrequency: nextFreq,
      repeatWeekdays: nextFreq === "weekly" ? weekdaySync.weekdays : [],
      weeklyAnchor: anchor,
      weeklySuggested: true,
      repeatInterval: draft.repeatInterval || "1",
    });
  };

  const handleToggleWeekday = (day: number) => {
    const res = toggleWeeklyDay({
      currentDays: draft.repeatWeekdays,
      suggested: draft.weeklySuggested,
      toggledDay: day,
      anchorDate: draft.weeklyAnchor || draft.startDate,
    });
    const delta =
      res.alignedDate && draft.startDate
        ? daySpan(draft.startDate, res.alignedDate)
        : 0;
    patch({
      repeatWeekdays: res.weekdays,
      weeklySuggested: res.suggested,
      startDate: res.alignedDate,
      lastDate: delta ? addDays(draft.lastDate, delta) : draft.lastDate,
      startChoice: null,
      endChoice: null,
    });
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (formLocked || offline) return;
    setLocalError("");

    const writesRule = editing ? isSeriesEdit : repeated;
    if (writesRule && !canSaveInterval(draft.repeatInterval, editing?.rule?.interval)) {
      setLocalError(timeErrorMessage(timeFailure("invalid_recurrence_interval")));
      return;
    }
    if (locationOver) {
      setLocalError("地点超过 1024 UTF-8 字节上限。");
      return;
    }
    if (descriptionOver) {
      setLocalError("描述超过 8192 UTF-8 字节上限。");
      return;
    }

    onSetPreparing(true);
    try {
      let nextTime: EventTime;
      const origTime = editing?.data.time;
      if (isMilestone) {
        if (!draft.milestoneAllDay) {
          const local = combineDateClock(draft.startDate, draft.startClock);
          const resolved = await resolveLocalTime({
            io,
            local,
            timeZone: draft.zone,
            original: draft.originalStart,
            checkZone: true,
            choice: draft.startChoice,
            label: "开始时间",
          });
          if (!resolved.ok) {
            patch({ startChoice: resolved.choice });
            setLocalError(resolved.message);
            return;
          }
          nextTime = {
            type: "instant",
            at: resolved.instant,
            time_zone:
              origTime?.type === "instant" && resolved.instant === origTime.at
                ? origTime.time_zone
                : draft.zone,
          };
        } else {
          nextTime = { type: "date", date: draft.startDate };
        }
      } else if (draft.activityAllDay) {
        if (!draft.startDate || !draft.lastDate || draft.lastDate < draft.startDate) {
          throw timeFailure("invalid_event_interval");
        }
        nextTime = {
          type: "all_day",
          start_date: draft.startDate,
          end_date: addDays(draft.lastDate, 1),
        };
      } else {
        const startLocal = combineDateClock(draft.startDate, draft.startClock);
        const endLocal = combineDateClock(
          draft.explicitEnd ? draft.lastDate : draft.startDate,
          draft.endClock,
        );
        const startRes = await resolveLocalTime({
          io,
          local: startLocal,
          timeZone: draft.zone,
          original: draft.originalStart,
          checkZone: true,
          choice: draft.startChoice,
          label: "开始时间",
        });
        if (!startRes.ok) {
          patch({ startChoice: startRes.choice });
          setLocalError(startRes.message);
          return;
        }
        const endRes = await resolveLocalTime({
          io,
          local: endLocal,
          timeZone: draft.zone,
          original: draft.originalEnd,
          checkZone: true,
          choice: draft.endChoice,
          label: "结束时间",
        });
        if (!endRes.ok) {
          patch({ endChoice: endRes.choice });
          setLocalError(endRes.message);
          return;
        }
        const unchanged =
          origTime?.type === "timed" &&
          startRes.instant === origTime.start_at &&
          endRes.instant === origTime.end_at;
        nextTime = {
          type: "timed",
          start_at: startRes.instant,
          end_at: endRes.instant,
          time_zone: unchanged && origTime.type === "timed" ? origTime.time_zone : draft.zone,
        };
      }

      const descriptionRaw = preserveLineEndings(
        draft.description,
        editing?.data.description,
      );
      const locationRaw = preserveLineEndings(
        draft.location,
        editing?.data.location,
      );
      const body: Record<string, unknown> = {
        request_id: crypto.randomUUID(),
        base_version: editing?.version ?? 0,
        data: {
          title: draft.title,
          description: descriptionRaw || null,
          location: locationRaw || null,
          time: nextTime,
        },
      };
      let targetPath = writePath;
      const method: "POST" | "PUT" = editing ? "PUT" : "POST";
      if (!editing) {
        body.id = draft.createId;
        if (repeated) targetPath = "/event-series";
      }
      if (writesRule) {
        body.rule = buildRule();
      }
      onSetPreparing(false);
      onCommit(targetPath, method, body);
    } catch (error) {
      setLocalError(timeErrorMessage(error));
    } finally {
      onSetPreparing(false);
    }
  };

  const confirmDelete = () => {
    if (!editing || formLocked || offline) return;
    setDeleteOpen(false);
    onCommit(writePath, "DELETE", {
      request_id: crypto.randomUUID(),
      base_version: editing.version,
    });
  };

  const dialogTitle = editing?.series_id
    ? isSeriesEdit
      ? "编辑整个系列"
      : "仅编辑这一次"
    : editing
      ? "事件详情与编辑"
      : "新建事件";

  const versionText = editing?.series_id
    ? `系列 ${editing.series_id} · 版本 ${editing.version} · ${
        isSeriesEdit
          ? "影响所有默认实例，保留单次例外"
          : `原发生位置 ${editing.position}（${editing.nominal_date}） · 只影响这一次，改期仍保留原身份`
      }`
    : editing
      ? `服务器版本 ${editing.version} · 修改日期和时间即可移动日程`
      : repeated
        ? "创建重复系列 · 允许与其他事件重叠"
        : "创建单次事件 · 允许与其他事件重叠";

  const deleteLabel = editing?.series_id
    ? isSeriesEdit
      ? "删除整个系列"
      : "取消这一次"
    : "删除事件";

  const deleteTitle = editing?.series_id
    ? isSeriesEdit
      ? "删除整个重复系列？"
      : "取消这一次重复实例？"
    : "删除事件？";

  const deleteDesc = editing?.series_id
    ? isSeriesEdit
      ? "将永久删除整个系列及其全部单次例外，此操作不可撤销。"
      : `仅取消原发生位置 ${editing.position}（${editing.nominal_date}）这一实例，其他实例不受影响。之后可在重复系列管理中恢复原安排。`
    : "将永久删除该事件，此操作不可撤销。";

  const saveLabel = editing?.series_id
    ? isSeriesEdit
      ? "保存整个系列"
      : "保存这一次"
    : "保存事件";

  const frequencyOptions = [
    ...(editing?.series_id ? [] : [{ value: "none", label: "不重复" }]),
    { value: "daily", label: "每天" },
    { value: "weekly", label: "每周" },
    { value: "monthly", label: "每月" },
    { value: "yearly", label: "每年" },
  ];

  const intervalOptions = buildIntervalOptions(
    draft.repeatFrequency === "none" ? "daily" : draft.repeatFrequency,
    editing?.rule?.interval,
    draft.repeatInterval,
  );

  const errorText = localError || externalError || "";

  return (
    <>
      <Dialog
        open={open}
        onOpenChange={(next) => {
          if (!next) onClose();
        }}
        title={dialogTitle}
        titleId={titleId}
        className="w-[min(560px,calc(100vw-24px))]"
        footer={
          <div className="flex w-full flex-wrap items-center gap-2">
            {editing ? (
              <Button
                variant="destructive"
                size="sm"
                disabled={formLocked || offline}
                onClick={() => setDeleteOpen(true)}
              >
                <Trash2 />
                <span>{deleteLabel}</span>
              </Button>
            ) : null}
            <span className="flex-1" />
            <Button variant="secondary" size="sm" onClick={onClose}>
              取消
            </Button>
            <Button
              type="submit"
              form="hub-event-form"
              variant="primary"
              size="sm"
              disabled={formLocked || offline}
            >
              {saveLabel}
            </Button>
          </div>
        }
      >
        <form
          id="hub-event-form"
          onSubmit={(e) => void handleSubmit(e)}
          className="space-y-4"
        >
          {/* Create-mode 3-way type switcher */}
          {!editing ? (
            <div
              role="group"
              aria-label="新建类型"
              className="grid grid-cols-3 gap-1 rounded-lg border border-line-subtle bg-input p-1"
            >
              <button
                type="button"
                disabled={formLocked}
                aria-pressed={!isMilestone}
                onClick={() => patch({ kind: "timed" })}
                className={cn(
                  "cursor-pointer rounded-md py-1.5 text-xs font-medium transition-colors disabled:opacity-45",
                  !isMilestone
                    ? "bg-elevated text-ink shadow-sm"
                    : "text-ink-secondary hover:text-ink",
                )}
              >
                活动
              </button>
              <button
                type="button"
                disabled={formLocked}
                aria-pressed={false}
                onClick={() => onSwitchToTodo(draft)}
                className="cursor-pointer rounded-md py-1.5 text-xs font-medium text-ink-secondary transition-colors hover:text-ink disabled:opacity-45"
              >
                任务
              </button>
              <button
                type="button"
                disabled={formLocked}
                aria-pressed={isMilestone}
                onClick={() => patch({ kind: "milestone" })}
                className={cn(
                  "cursor-pointer rounded-md py-1.5 text-xs font-medium transition-colors disabled:opacity-45",
                  isMilestone
                    ? "bg-elevated text-ink shadow-sm"
                    : "text-ink-secondary hover:text-ink",
                )}
              >
                关键节点
              </button>
            </div>
          ) : null}

          <div className="space-y-1">
            <label htmlFor="hub-event-title" className="sr-only">
              事件标题
            </label>
            <Input
              id="hub-event-title"
              autoFocus
              required
              autoComplete="off"
              disabled={formLocked}
              value={draft.title}
              placeholder="添加标题"
              onChange={(e) => patch({ title: e.target.value })}
              className="h-10 text-base font-medium"
            />
          </div>

          {/* Scope selector for recurring instances */}
          {editing?.series_id && editing.position !== undefined ? (
            <div className="space-y-1.5 rounded-xl border border-line-subtle bg-input/70 p-3">
              <label
                htmlFor="hub-event-scope"
                className="text-xs font-medium text-ink-secondary"
              >
                本次操作范围
              </label>
              <Select
                id="hub-event-scope"
                disabled={formLocked}
                value={editing.scope ?? "instance"}
                options={[
                  { value: "instance", label: "仅这一次 · 修改或取消当前实例" },
                  { value: "series", label: "整个系列 · 编辑默认内容或删除全部" },
                ]}
                onValueChange={(next) => {
                  void onChangeScope(
                    editing,
                    next as "instance" | "series",
                  );
                }}
              />
              <p className="text-[11px] text-ink-muted">
                切换范围会重新载入对应表单。没有“这一次及以后”操作。
              </p>
            </div>
          ) : null}

          {/* Type switcher when editing existing single event */}
          {editing ? (
            <div className="grid grid-cols-[64px_minmax(0,1fr)] items-center gap-2">
              <label
                htmlFor="hub-event-kind"
                className="text-xs font-medium text-ink-secondary"
              >
                类型
              </label>
              <Select
                id="hub-event-kind"
                disabled={scheduleDisabled}
                value={draft.kind}
                options={[
                  { value: "timed", label: "活动" },
                  { value: "milestone", label: "关键节点" },
                ]}
                onValueChange={(next) =>
                  patch({
                    kind: next as "timed" | "milestone",
                    startChoice: null,
                    endChoice: null,
                  })
                }
              />
            </div>
          ) : null}

          {timed && draft.zone !== calendarZone ? (
            <p className="text-xs text-warning">
              {isSeriesEdit
                ? `系列按原时区重复 · ${draft.zone}`
                : `当前表单使用 ${draft.zone}`}
            </p>
          ) : null}

          {/* Recurrence configuration */}
          {(!editing || isSeriesEdit) ? (
            <div className="space-y-2.5">
              <div className="grid grid-cols-[64px_minmax(0,1fr)] items-center gap-2">
                <label
                  htmlFor="hub-event-repeat"
                  className="text-xs font-medium text-ink-secondary"
                >
                  重复
                </label>
                <Select
                  id="hub-event-repeat"
                  disabled={repeatDisabled}
                  value={draft.repeatFrequency}
                  options={frequencyOptions}
                  onValueChange={(next) =>
                    handleRepeatFrequencyChange(
                      next as "none" | RecurrenceFrequency,
                    )
                  }
                />
              </div>

              {repeated ? (
                <p
                  aria-live="polite"
                  className="text-xs text-accent tabular-nums"
                >
                  {currentRuleSummary}
                </p>
              ) : null}

              {showRepeatConfig ? (
                <div className="space-y-2.5 rounded-xl border border-line-subtle bg-input/60 p-3">
                  {draft.repeatFrequency === "weekly" ? (
                    <fieldset className="space-y-1.5">
                      <legend className="text-xs font-medium text-ink-secondary">
                        每周重复日，可多选
                      </legend>
                      <div className="flex flex-wrap gap-1.5">
                        {WEEKDAY_LABELS.map((label, idx) => {
                          const dayNum = idx + 1;
                          const checked = draft.repeatWeekdays.includes(dayNum);
                          return (
                            <label
                              key={dayNum}
                              className={cn(
                                "inline-flex cursor-pointer items-center gap-1.5 rounded-md border px-2 py-1 text-xs transition-colors",
                                checked
                                  ? "border-accent/55 bg-accent-soft text-[#d4daff]"
                                  : "border-line bg-surface text-ink-secondary hover:border-line-strong",
                                scheduleDisabled && "cursor-not-allowed opacity-50",
                              )}
                            >
                              <input
                                type="checkbox"
                                checked={checked}
                                disabled={scheduleDisabled}
                                onChange={() => handleToggleWeekday(dayNum)}
                                className="sr-only"
                              />
                              <span>周{label}</span>
                            </label>
                          );
                        })}
                      </div>
                    </fieldset>
                  ) : null}

                  <details
                    open={draft.repeatOptionsOpen}
                    onToggle={(e) =>
                      patch({
                        repeatOptionsOpen: (e.currentTarget as HTMLDetailsElement)
                          .open,
                      })
                    }
                    className="space-y-2"
                  >
                    <summary className="cursor-pointer text-xs font-medium text-ink-secondary hover:text-ink">
                      间隔与结束条件
                    </summary>
                    <div className="mt-2 grid grid-cols-1 gap-3 sm:grid-cols-2">
                      <div className="space-y-1">
                        <label
                          htmlFor="hub-repeat-interval"
                          className="text-xs text-ink-secondary"
                        >
                          间隔
                        </label>
                        <Select
                          id="hub-repeat-interval"
                          disabled={scheduleDisabled}
                          value={draft.repeatInterval}
                          options={intervalOptions}
                          onValueChange={(next) =>
                            patch({ repeatInterval: next })
                          }
                        />
                      </div>
                      <div className="space-y-1">
                        <label
                          htmlFor="hub-repeat-ending"
                          className="text-xs text-ink-secondary"
                        >
                          结束条件
                        </label>
                        <Select
                          id="hub-repeat-ending"
                          disabled={scheduleDisabled}
                          value={draft.repeatEnding}
                          options={[
                            { value: "never", label: "不结束" },
                            { value: "count", label: "指定次数" },
                            { value: "until", label: "指定日期（包含）" },
                          ]}
                          onValueChange={(next) => {
                            const ending = next as "never" | "count" | "until";
                            patch({
                              repeatEnding: ending,
                              repeatUntil:
                                ending === "until" &&
                                draft.repeatUntil < draft.startDate
                                  ? draft.startDate
                                  : draft.repeatUntil,
                            });
                          }}
                        />
                      </div>
                    </div>

                    {draft.repeatEnding === "count" ? (
                      <div className="mt-2 space-y-1">
                        <label
                          htmlFor="hub-repeat-count"
                          className="text-xs text-ink-secondary"
                        >
                          总次数（包含起始实例，1–1000000）
                        </label>
                        <Input
                          id="hub-repeat-count"
                          type="number"
                          min={1}
                          max={1000000}
                          required
                          disabled={scheduleDisabled}
                          value={draft.repeatCount}
                          onChange={(e) =>
                            patch({ repeatCount: e.target.value })
                          }
                        />
                      </div>
                    ) : null}

                    {draft.repeatEnding === "until" ? (
                      <div className="mt-2 space-y-1">
                        <label
                          htmlFor="hub-repeat-until"
                          className="text-xs text-ink-secondary"
                        >
                          最后发生日期（系列本地日期，包含）
                        </label>
                        <input
                          id="hub-repeat-until"
                          type="date"
                          required
                          min={draft.startDate}
                          max="9998-12-31"
                          disabled={scheduleDisabled}
                          value={draft.repeatUntil}
                          onChange={(e) =>
                            patch({ repeatUntil: e.target.value })
                          }
                          className="h-9 w-full rounded-lg border border-line bg-input px-3 text-[13px] text-ink tabular-nums disabled:opacity-45"
                        />
                      </div>
                    ) : null}

                    <p className="mt-2 text-[11px] leading-relaxed text-ink-muted">
                      从首次开始计次。月末遇短月取该月最后一天。夏令时跳过不存在的时刻，遇到重复时刻取较早一次。
                    </p>
                  </details>
                </div>
              ) : null}

              {scheduleLocked ? (
                <StatusBanner tone="warning" className="px-3 py-2 text-xs">
                  已有单次例外：整组仅可修改标题、描述和地点。规则与时间已锁定，单次修改和取消均保留。
                </StatusBanner>
              ) : null}
            </div>
          ) : (
            <p className="text-xs text-accent tabular-nums">
              {currentRuleSummary}
            </p>
          )}

          {/* Date & Time Range */}
          <div className="space-y-2.5 rounded-xl border border-line-subtle bg-input/55 p-3">
            <div className="grid grid-cols-[44px_minmax(0,1fr)] items-center gap-2">
              <label
                htmlFor="hub-event-start-date"
                className="text-xs font-medium text-ink-secondary"
              >
                {repeated && !isInstanceEdit ? "首次" : "日期"}
              </label>
              <div className="flex flex-wrap items-center gap-2">
                <input
                  id="hub-event-start-date"
                  type="date"
                  required
                  min="1900-01-01"
                  max="9998-12-31"
                  disabled={scheduleDisabled}
                  value={draft.startDate}
                  onChange={(e) => handleStartDateChange(e.target.value)}
                  className="h-9 min-w-[140px] flex-1 rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
                />
                {timed ? (
                  <div className="flex items-center gap-1.5">
                    <input
                      id="hub-event-start-clock"
                      type="time"
                      required
                      step={draft.startHasSeconds ? 1 : 60}
                      disabled={scheduleDisabled}
                      aria-label={isMilestone ? "发生时间" : "开始时间"}
                      value={draft.startClock}
                      onChange={(e) => handleStartClockChange(e.target.value)}
                      className="h-9 rounded-lg border border-line bg-input px-2 text-xs text-ink tabular-nums disabled:opacity-45"
                    />
                    {!isMilestone ? (
                      <>
                        <span aria-hidden="true" className="text-ink-muted">
                          –
                        </span>
                        <input
                          id="hub-event-end-clock"
                          type="time"
                          required
                          step={draft.endHasSeconds ? 1 : 60}
                          disabled={scheduleDisabled}
                          aria-label="结束时间"
                          value={draft.endClock}
                          onChange={(e) => handleEndClockChange(e.target.value)}
                          className="h-9 rounded-lg border border-line bg-input px-2 text-xs text-ink tabular-nums disabled:opacity-45"
                        />
                      </>
                    ) : null}
                  </div>
                ) : null}
              </div>
            </div>

            {!isMilestone && draft.explicitEnd ? (
              <div className="grid grid-cols-[44px_minmax(0,1fr)] items-center gap-2">
                <label
                  htmlFor="hub-event-last-date"
                  className="text-xs font-medium text-ink-secondary"
                >
                  结束日
                </label>
                <input
                  id="hub-event-last-date"
                  type="date"
                  required
                  min={draft.startDate}
                  max="9998-12-31"
                  disabled={scheduleDisabled}
                  value={draft.lastDate}
                  onChange={(e) =>
                    patch({
                      autoDuration: 0,
                      explicitEnd: true,
                      lastDate: e.target.value,
                      endChoice: null,
                    })
                  }
                  className="h-9 rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
                />
              </div>
            ) : null}

            <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
              <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-ink-secondary">
                <input
                  type="checkbox"
                  checked={allDay}
                  disabled={scheduleDisabled}
                  onChange={(e) => {
                    const checked = e.target.checked;
                    if (isMilestone) {
                      patch({ milestoneAllDay: checked, startChoice: null });
                    } else {
                      patch({
                        activityAllDay: checked,
                        startChoice: null,
                        endChoice: null,
                      });
                    }
                  }}
                  className="size-3.5 rounded accent-[#8b95ff]"
                />
                <span>全天</span>
              </label>
              {!isMilestone ? (
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={scheduleDisabled}
                  aria-expanded={draft.explicitEnd}
                  onClick={handleToggleCrossDay}
                  className="h-7 px-2 text-xs text-accent"
                >
                  {draft.explicitEnd ? "同日" : "跨日"}
                </Button>
              ) : null}
            </div>

            {timed && draft.startChoice ? (
              <div className="space-y-1 pt-1">
                <label className="text-xs text-warning">
                  开始时间夏令时歧义偏移选择
                </label>
                <Select
                  aria-label="开始时间歧义偏移选择"
                  disabled={scheduleDisabled}
                  value={draft.startChoice.value}
                  placeholder="请选择明确偏移…"
                  options={draft.startChoice.options}
                  onValueChange={(value) =>
                    patch({
                      startChoice: draft.startChoice
                        ? { ...draft.startChoice, value }
                        : null,
                    })
                  }
                />
              </div>
            ) : null}

            {timed && !isMilestone && draft.endChoice ? (
              <div className="space-y-1 pt-1">
                <label className="text-xs text-warning">
                  结束时间夏令时歧义偏移选择
                </label>
                <Select
                  aria-label="结束时间歧义偏移选择"
                  disabled={scheduleDisabled}
                  value={draft.endChoice.value}
                  placeholder="请选择明确偏移…"
                  options={draft.endChoice.options}
                  onValueChange={(value) =>
                    patch({
                      endChoice: draft.endChoice
                        ? { ...draft.endChoice, value }
                        : null,
                    })
                  }
                />
              </div>
            ) : null}
          </div>

          {/* Location */}
          <div className="space-y-1">
            <div className="flex items-center justify-between text-xs">
              <label
                htmlFor="hub-event-location"
                className="font-medium text-ink-secondary"
              >
                地点
              </label>
              <span
                className={cn(
                  "tabular-nums",
                  locationOver ? "text-danger" : "text-ink-muted",
                )}
              >
                {locationBytes}/{LOCATION_LIMIT}
              </span>
            </div>
            <textarea
              id="hub-event-location"
              rows={1}
              disabled={formLocked}
              aria-invalid={locationOver}
              value={draft.location}
              onChange={(e) => patch({ location: e.target.value })}
              className="w-full rounded-lg border border-line bg-input px-3 py-2 text-[13px] text-ink placeholder:text-ink-muted transition-colors hover:border-line-strong focus-visible:border-accent focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-ring/45 disabled:opacity-45"
            />
            {locationOver ? (
              <p role="alert" className="text-xs text-danger">
                地点超过字节上限
              </p>
            ) : null}
          </div>

          {/* Description */}
          <div className="space-y-1">
            <div className="flex items-center justify-between text-xs">
              <label
                htmlFor="hub-event-description"
                className="font-medium text-ink-secondary"
              >
                描述
              </label>
              <span
                className={cn(
                  "tabular-nums",
                  descriptionOver ? "text-danger" : "text-ink-muted",
                )}
              >
                {descriptionBytes}/{DESCRIPTION_LIMIT}
              </span>
            </div>
            <textarea
              id="hub-event-description"
              rows={3}
              disabled={formLocked}
              aria-invalid={descriptionOver}
              value={draft.description}
              onChange={(e) => patch({ description: e.target.value })}
              className="w-full rounded-lg border border-line bg-input px-3 py-2 text-[13px] text-ink placeholder:text-ink-muted transition-colors hover:border-line-strong focus-visible:border-accent focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-ring/45 disabled:opacity-45"
            />
            {descriptionOver ? (
              <p role="alert" className="text-xs text-danger">
                描述超过字节上限
              </p>
            ) : null}
          </div>

          {editing ? (
            <details className="rounded-lg border border-line-subtle bg-input/40 px-3 py-2 text-xs">
              <summary className="cursor-pointer font-medium text-ink-secondary">
                版本与同步信息
              </summary>
              <p className="mt-1.5 text-ink-muted tabular-nums">{versionText}</p>
            </details>
          ) : null}

          {errorText ? (
            <div
              role="alert"
              className="flex items-start gap-2 rounded-lg border border-danger/35 bg-danger-soft px-3 py-2 text-xs text-[#f8c4cd]"
            >
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <span>{errorText}</span>
            </div>
          ) : null}

          {isPendingWrite ? (
            <Button
              variant="primary"
              size="sm"
              disabled={busy || offline}
              onClick={onRetryPending}
            >
              <RotateCw />
              <span>重试此原请求</span>
            </Button>
          ) : null}

          {conflictVisible && editing ? (
            <Button
              variant="outline"
              size="sm"
              disabled={formLocked || offline}
              onClick={() => onReload(editing)}
            >
              载入最新版本（替换当前表单）
            </Button>
          ) : null}
        </form>
      </Dialog>

      <AlertDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={deleteTitle}
        description={deleteDesc}
        confirmLabel={editing?.series_id ? (isSeriesEdit ? "确认删除全部" : "确认取消这一次") : "确认永久删除"}
        destructive
        busy={busy}
        onConfirm={confirmDelete}
      />
    </>
  );
}
