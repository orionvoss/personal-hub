import {
  AlertTriangle,
  ArrowLeft,
  FolderOpen,
  Plus,
  RotateCw,
  Trash2,
} from "lucide-react";
import { useId, useState, type FormEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { Todo, TodoPlanSlot, WorkspaceIO } from "@/core/types";
import { cn } from "@/lib/utils";
import {
  addDays,
  advanceClockMinutes,
  clockToMinutes,
  combineDateClock,
  daySpan,
  normalizeLocalDateTime,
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
  ProjectSnapshot,
  RecurrenceFrequency,
  RecurrenceRule,
  TodoDraftState,
  TodoExtraPlanDraft,
} from "./types";
import { timeErrorMessage, timeFailure } from "./validation";

const MAX_EXTRA_PLANS = 31;

export function createInitialTodoDraft({
  editing,
  defaults = {},
  selectedDate,
  calendarZone,
  time,
}: {
  editing: Todo | null;
  defaults?: { parent_id?: string | null; primary_project_id?: string | null };
  selectedDate: string;
  calendarZone: string;
  time: TimeDisplay;
}): TodoDraftState {
  const relation = editing?.relations ?? {
    parent_id: defaults.parent_id ?? null,
    primary_project_id: defaults.primary_project_id ?? null,
    project_ids: [],
  };

  const timedPlan = editing?.plan && !editing.plan.date ? editing.plan : null;
  const planDay = editing?.plan?.date || (timedPlan?.start_at ? time.parts(timedPlan.start_at, calendarZone).date : selectedDate);
  const planLast = timedPlan?.end_at
    ? time.parts(timedPlan.end_at, calendarZone).date
    : planDay;
  const planStartLocal = timedPlan?.start_at
    ? time.localInput(timedPlan.start_at, calendarZone)
    : `${planDay}T09:00:00`;
  const planEndLocal = timedPlan?.end_at
    ? time.localInput(timedPlan.end_at, calendarZone)
    : `${planLast}T09:30:00`;
  const startSplit = splitLocalForClock(planStartLocal);
  const endSplit = splitLocalForClock(planEndLocal);

  const extraPlans: TodoExtraPlanDraft[] = (editing?.extra_plans ?? []).map(
    (slot, idx) => {
      const sLocal = time.localInput(slot.start_at!, calendarZone);
      const eLocal = time.localInput(slot.end_at!, calendarZone);
      return {
        id: idx + 1,
        zone: calendarZone,
        savedZone: slot.time_zone,
        start: {
          value: sLocal,
          original: { at: slot.start_at!, local: sLocal, zone: slot.time_zone ?? calendarZone },
          choice: null,
        },
        end: {
          value: eLocal,
          original: { at: slot.end_at!, local: eLocal, zone: slot.time_zone ?? calendarZone },
          choice: null,
        },
      };
    },
  );

  const d = editing?.deadline;
  const deadlineLocal =
    d?.type === "instant"
      ? time.localInput(d.at, calendarZone)
      : `${selectedDate}T17:00:00`;

  const completedLocal = editing?.completed_at
    ? time.localInput(editing.completed_at, calendarZone)
    : "";

  return {
    editing,
    createId: `t-${crypto.randomUUID()}`,
    title: editing?.title ?? "",
    defaults,
    planKind: timedPlan ? "timed" : !editing || editing.plan ? "all_day" : "none",
    planZone: calendarZone,
    planStartDate: planDay,
    planLastDate: planLast,
    planExplicitEnd: planLast !== planDay,
    planAutoDuration: timedPlan ? 0 : 30,
    planStartClock: startSplit.clock || "09:00",
    planEndClock: endSplit.clock || "09:30",
    planStartHasSeconds: startSplit.hasSeconds,
    planEndHasSeconds: endSplit.hasSeconds,
    planStartOriginal: timedPlan?.start_at
      ? { local: planStartLocal, zone: timedPlan.time_zone ?? calendarZone, at: timedPlan.start_at }
      : null,
    planEndOriginal: timedPlan?.end_at
      ? { local: planEndLocal, zone: timedPlan.time_zone ?? calendarZone, at: timedPlan.end_at }
      : null,
    planStartChoice: null,
    planEndChoice: null,
    extraPlans,
    nextExtraId: extraPlans.length + 1,
    deadlineKind: d?.type ?? "none",
    deadlineDate: d?.type === "date" ? d.date : selectedDate,
    deadlineZone: calendarZone,
    deadlineLocal,
    deadlineOriginal:
      d?.type === "instant"
        ? { local: deadlineLocal, zone: calendarZone, deadline: structuredClone(d) }
        : null,
    deadlineChoice: null,
    completed: Boolean(editing?.completed),
    completedZone: calendarZone,
    completedAtLocal: completedLocal,
    completedOriginal: editing?.completed_at
      ? { local: completedLocal, zone: calendarZone, at: editing.completed_at }
      : null,
    completedChoice: null,
    parentId: relation.parent_id ?? "",
    primaryProjectId: relation.primary_project_id ?? "",
    projectIds: [...relation.project_ids],
    projectSearch: "",
    quickRepeat: {
      frequency: "",
      interval: "1",
      ending: "never",
      count: "10",
      until: planDay,
      weekdays: [],
      anchor: planDay,
      suggested: true,
      optionsOpen: false,
    },
    advancedOpen: Boolean(editing?.completed || editing?.extra_plans?.length),
    relationsOpen: Boolean(
      editing ||
        relation.parent_id ||
        relation.primary_project_id ||
        relation.project_ids.length,
    ),
    fromEventPaired: false,
  };
}

export interface TodoEditorDialogProps {
  open: boolean;
  draft: TodoDraftState;
  calendarZone: string;
  projects: ProjectSnapshot[];
  allTasks: Todo[];
  canGoBack: boolean;
  io: WorkspaceIO;
  time: TimeDisplay;
  busy: boolean;
  isPendingWrite: boolean;
  offline: boolean;
  conflictVisible: boolean;
  externalError: string | null;
  onDraftChange: (next: TodoDraftState) => void;
  onClose: () => void;
  onBack: () => void;
  onCommit: (
    path: string,
    method: "POST" | "PATCH" | "DELETE",
    body: Record<string, unknown>,
    options?: { keepOpenWithTodo?: boolean },
  ) => void;
  onRetryPending: () => void;
  onReload: (id: string) => void;
  onOpenParent: (parentId: string, currentDraft: TodoDraftState) => void;
  onOpenChild: (childId: string, currentDraft: TodoDraftState) => void;
  onNewSubtask: (parentId: string, currentDraft: TodoDraftState) => void;
  onOpenPrimaryProject: (projectId: string, currentDraft: TodoDraftState) => void;
  onOpenSourceSeries: (seriesId: string) => void;
  onSwitchToEvent: (draft: TodoDraftState, milestone: boolean) => void;
  onSetPreparing: (preparing: boolean) => void;
}

export function TodoEditorDialog({
  open,
  draft,
  calendarZone,
  projects,
  allTasks,
  canGoBack,
  io,
  time,
  busy,
  isPendingWrite,
  offline,
  conflictVisible,
  externalError,
  onDraftChange,
  onClose,
  onBack,
  onCommit,
  onRetryPending,
  onReload,
  onOpenParent,
  onOpenChild,
  onNewSubtask,
  onOpenPrimaryProject,
  onOpenSourceSeries,
  onSwitchToEvent,
  onSetPreparing,
}: TodoEditorDialogProps) {
  const titleId = useId();
  const [localError, setLocalError] = useState("");
  const [deleteOpen, setDeleteOpen] = useState(false);

  const editing = draft.editing;
  const formLocked = busy || isPendingWrite;
  const isRecurring = Boolean(draft.quickRepeat.frequency);
  const canQuickRepeat =
    !editing &&
    draft.planKind === "all_day" &&
    draft.deadlineKind === "none" &&
    !draft.completed &&
    draft.extraPlans.length === 0;

  const patch = (partial: Partial<TodoDraftState>) => {
    onDraftChange({ ...draft, ...partial });
  };

  const patchRepeat = (partial: Partial<TodoDraftState["quickRepeat"]>) => {
    onDraftChange({
      ...draft,
      quickRepeat: { ...draft.quickRepeat, ...partial },
    });
  };

  const projectTitle = (id: string) =>
    projects.find((p) => p.id === id)?.data?.title ?? id;
  const taskTitle = (id: string) =>
    allTasks.find((t) => t.id === id)?.title ?? id;

  const primaryProjectOptions = [
    { value: "", label: "我的任务" },
    ...projects
      .filter((p) => !p.deleted && p.data)
      .map((p) => ({
        value: p.id,
        label: `${p.data!.title} · ${p.data!.kind === "period" ? "时期" : "项目"}${
          p.data!.parent_id ? ` / ${projectTitle(p.data!.parent_id)}` : ""
        }`,
      })),
    ...(draft.primaryProjectId &&
    !projects.some((p) => p.id === draft.primaryProjectId)
      ? [{ value: draft.primaryProjectId, label: draft.primaryProjectId }]
      : []),
  ];

  const parentTaskOptions = [
    { value: "", label: "无父任务" },
    ...allTasks
      .filter((t) => !t.deleted && t.id !== editing?.id)
      .map((t) => ({
        value: t.id,
        label: `${t.title}${
          t.relations?.parent_id ? ` / ${taskTitle(t.relations.parent_id)}` : ""
        }`,
      })),
    ...(draft.parentId && !allTasks.some((t) => t.id === draft.parentId)
      ? [{ value: draft.parentId, label: draft.parentId }]
      : []),
  ];

  const linkedProjectChoices = [
    ...projects.filter((p) => !p.deleted && p.data),
    ...draft.projectIds
      .filter((id) => !projects.some((p) => p.id === id))
      .map((id) => ({
        id,
        version: 1,
        deleted: false,
        data: {
          kind: "project" as const,
          title: id,
          description: null,
          start_date: null,
          end_date: null,
          parent_id: null,
        },
      })),
  ];

  const filteredLinkChoices = linkedProjectChoices.filter((p) => {
    const q = draft.projectSearch.trim().toLocaleLowerCase();
    if (!q) return true;
    const text = `${p.data!.title} · ${p.data!.kind === "period" ? "时期" : "项目"}`;
    return text.toLocaleLowerCase().includes(q);
  });

  const directChildren = editing
    ? allTasks.filter((t) => !t.deleted && t.relations?.parent_id === editing.id)
    : [];

  const handlePlanStartDateChange = (nextDate: string) => {
    let nextLast = draft.planLastDate;
    if (
      nextDate &&
      draft.planStartDate &&
      draft.planLastDate &&
      draft.planLastDate >= draft.planStartDate
    ) {
      nextLast = addDays(nextDate, daySpan(draft.planStartDate, draft.planLastDate));
    } else if (!draft.planExplicitEnd) {
      nextLast = nextDate;
    }
    const anchorResult = syncWeeklyAnchorDate({
      newDate: nextDate,
      isWeekly: draft.quickRepeat.frequency === "weekly",
      suggested: draft.quickRepeat.suggested,
      currentDays: draft.quickRepeat.weekdays,
    });
    const alignedDate =
      draft.quickRepeat.frequency === "weekly" && anchorResult.alignedDate
        ? anchorResult.alignedDate
        : nextDate;
    const delta =
      nextDate && alignedDate ? daySpan(nextDate, alignedDate) : 0;
    patch({
      planStartDate: alignedDate,
      planLastDate: delta ? addDays(nextLast, delta) : nextLast,
      planStartChoice: null,
      planEndChoice: null,
      quickRepeat: {
        ...draft.quickRepeat,
        anchor: anchorResult.anchor,
        suggested: anchorResult.suggested,
        weekdays: anchorResult.weekdays,
        until:
          draft.quickRepeat.ending === "until" &&
          draft.quickRepeat.until < alignedDate
            ? alignedDate
            : draft.quickRepeat.until,
      },
    });
  };

  const handlePlanStartClockChange = (nextClock: string) => {
    let nextEndClock = draft.planEndClock;
    let nextLast = draft.planLastDate;
    let nextExplicit = draft.planExplicitEnd;
    if (draft.planAutoDuration && nextClock && draft.planStartDate) {
      nextEndClock = advanceClockMinutes(
        draft.planStartDate,
        nextClock,
        draft.planAutoDuration,
      );
    }
    if (!draft.planExplicitEnd && draft.planStartDate && nextClock && nextEndClock) {
      const s = clockToMinutes(nextClock);
      const e = clockToMinutes(nextEndClock);
      const overnight = s !== null && e !== null && e < s;
      nextLast = overnight ? addDays(draft.planStartDate, 1) : draft.planStartDate;
      nextExplicit = overnight;
    }
    patch({
      planStartClock: nextClock,
      planEndClock: nextEndClock,
      planLastDate: nextLast,
      planExplicitEnd: nextExplicit,
      planStartChoice: null,
      planEndChoice: null,
    });
  };

  const handlePlanEndClockChange = (nextClock: string) => {
    let nextLast = draft.planLastDate;
    let nextExplicit = draft.planExplicitEnd;
    if (!draft.planExplicitEnd && draft.planStartDate && draft.planStartClock && nextClock) {
      const s = clockToMinutes(draft.planStartClock);
      const e = clockToMinutes(nextClock);
      const overnight = s !== null && e !== null && e < s;
      nextLast = overnight ? addDays(draft.planStartDate, 1) : draft.planStartDate;
      nextExplicit = overnight;
    }
    patch({
      planAutoDuration: 0,
      planEndClock: nextClock,
      planLastDate: nextLast,
      planExplicitEnd: nextExplicit,
      planEndChoice: null,
    });
  };

  const handleRemoveFirstPlan = () => {
    if (draft.extraPlans.length === 0) {
      patch({
        planKind: "none",
        planStartChoice: null,
        planEndChoice: null,
        quickRepeat: { ...draft.quickRepeat, frequency: "" },
      });
      return;
    }
    const [firstExtra, ...rest] = draft.extraPlans;
    if (!firstExtra) return;
    const sSplit = splitLocalForClock(firstExtra.start.value);
    const eSplit = splitLocalForClock(firstExtra.end.value);
    patch({
      planKind: "timed",
      planZone: firstExtra.zone,
      planStartDate: sSplit.date,
      planStartClock: sSplit.clock,
      planStartHasSeconds: sSplit.hasSeconds,
      planLastDate: eSplit.date,
      planEndClock: eSplit.clock,
      planEndHasSeconds: eSplit.hasSeconds,
      planExplicitEnd: eSplit.date !== sSplit.date,
      planAutoDuration: 0,
      planStartOriginal: firstExtra.start.original
        ? {
            ...firstExtra.start.original,
            zone: firstExtra.savedZone ?? firstExtra.zone,
          }
        : null,
      planEndOriginal: firstExtra.end.original
        ? {
            ...firstExtra.end.original,
            zone: firstExtra.savedZone ?? firstExtra.zone,
          }
        : null,
      planStartChoice: firstExtra.start.choice,
      planEndChoice: firstExtra.end.choice,
      extraPlans: rest,
    });
  };

  const handleAddExtraPlan = () => {
    if (draft.extraPlans.length >= MAX_EXTRA_PLANS) {
      setLocalError("每项任务最多 32 个执行时段。");
      return;
    }
    const baseDate = draft.planStartDate || calendarZone;
    const fallbackDay = /^\d{4}-\d{2}-\d{2}$/.test(baseDate)
      ? baseDate
      : new Date().toISOString().slice(0, 10);
    const nextExtra: TodoExtraPlanDraft = {
      id: draft.nextExtraId,
      zone: draft.planZone,
      start: { value: `${fallbackDay}T09:00:00`, original: null, choice: null },
      end: { value: `${fallbackDay}T10:00:00`, original: null, choice: null },
    };
    patch({
      extraPlans: [...draft.extraPlans, nextExtra],
      nextExtraId: draft.nextExtraId + 1,
      advancedOpen: true,
    });
  };

  const patchExtra = (
    id: number,
    updater: (prev: TodoExtraPlanDraft) => TodoExtraPlanDraft,
  ) => {
    patch({
      extraPlans: draft.extraPlans.map((item) =>
        item.id === id ? updater(item) : item,
      ),
    });
  };

  const handleCompletedToggle = (checked: boolean) => {
    if (!checked) {
      patch({
        completed: false,
        completedAtLocal: "",
        completedOriginal: null,
        completedChoice: null,
      });
      return;
    }
    const defaultLocal =
      draft.completedAtLocal || time.localInput(new Date().toISOString(), draft.completedZone);
    patch({
      completed: true,
      completedAtLocal: defaultLocal,
      completedOriginal: draft.completedAtLocal
        ? draft.completedOriginal
        : { local: defaultLocal, zone: draft.completedZone, at: new Date().toISOString() },
      completedChoice: null,
      quickRepeat: { ...draft.quickRepeat, frequency: "" },
    });
  };

  const buildQuickRule = (): RecurrenceRule | null => {
    if (!draft.quickRepeat.frequency) return null;
    const ending =
      draft.quickRepeat.ending === "count"
        ? { type: "count" as const, count: Number(draft.quickRepeat.count) }
        : draft.quickRepeat.ending === "until"
          ? { type: "until" as const, date: draft.quickRepeat.until }
          : { type: "never" as const };
    return {
      frequency: draft.quickRepeat.frequency,
      interval: Number(draft.quickRepeat.interval),
      ending,
      weekdays:
        draft.quickRepeat.frequency === "weekly"
          ? [...draft.quickRepeat.weekdays]
          : [],
    };
  };

  const readRelations = () => {
    const project_ids = [...draft.projectIds].sort();
    if (!draft.parentId && !draft.primaryProjectId && project_ids.length === 0) {
      return null;
    }
    return {
      parent_id: draft.parentId || null,
      primary_project_id: draft.primaryProjectId || null,
      project_ids,
    };
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (formLocked || offline) return;
    setLocalError("");

    const rule = canQuickRepeat ? buildQuickRule() : null;
    if (rule && !canSaveInterval(draft.quickRepeat.interval, null)) {
      setLocalError(timeErrorMessage(timeFailure("invalid_recurrence_interval")));
      return;
    }

    onSetPreparing(true);
    try {
      const relations = readRelations();
      const body: Record<string, unknown> = {
        request_id: crypto.randomUUID(),
        base_version: editing?.version ?? 0,
      };
      if (!editing) body.id = draft.createId;

      if (rule) {
        body.data = {
          title: draft.title,
          relations,
          start_date: draft.planStartDate,
          rule,
          ended_on: null,
        };
        onSetPreparing(false);
        onCommit("/todo-series", "POST", body);
        return;
      }

      // Resolve deadline
      let deadline: Record<string, unknown> | null = null;
      if (draft.deadlineKind === "date") {
        deadline = { type: "date", date: draft.deadlineDate };
      } else if (draft.deadlineKind === "instant") {
        const normalized = normalizeLocalDateTime(draft.deadlineLocal);
        if (
          draft.deadlineOriginal &&
          normalized === normalizeLocalDateTime(draft.deadlineOriginal.local) &&
          draft.deadlineZone === draft.deadlineOriginal.zone
        ) {
          deadline = structuredClone(draft.deadlineOriginal.deadline) as unknown as Record<string, unknown>;
        } else {
          const res = await resolveLocalTime({
            io,
            local: normalized,
            timeZone: draft.deadlineZone,
            original: null,
            choice: draft.deadlineChoice,
            label: "截止时间",
          });
          if (!res.ok) {
            patch({ deadlineChoice: res.choice });
            setLocalError(res.message);
            return;
          }
          deadline = {
            type: "instant",
            at: res.instant,
            time_zone: draft.deadlineZone,
          };
        }
      }

      // Resolve first execution plan
      let plan: TodoPlanSlot | null = null;
      if (draft.planKind === "all_day") {
        plan = { date: draft.planStartDate };
      } else if (draft.planKind === "timed") {
        const startLocal = combineDateClock(
          draft.planStartDate,
          draft.planStartClock,
        );
        const endLocal = combineDateClock(
          draft.planExplicitEnd ? draft.planLastDate : draft.planStartDate,
          draft.planEndClock,
        );
        const startRes = await resolveLocalTime({
          io,
          local: startLocal,
          timeZone: draft.planZone,
          original: draft.planStartOriginal,
          choice: draft.planStartChoice,
          label: "计划开始时间",
        });
        if (!startRes.ok) {
          patch({ planStartChoice: startRes.choice });
          setLocalError(startRes.message);
          return;
        }
        const endRes = await resolveLocalTime({
          io,
          local: endLocal,
          timeZone: draft.planZone,
          original: draft.planEndOriginal,
          choice: draft.planEndChoice,
          label: "计划结束时间",
        });
        if (!endRes.ok) {
          patch({ planEndChoice: endRes.choice });
          setLocalError(endRes.message);
          return;
        }
        const unchanged =
          draft.planStartOriginal?.at === startRes.instant &&
          draft.planEndOriginal?.at === endRes.instant;
        plan = {
          start_at: startRes.instant,
          end_at: endRes.instant,
          time_zone:
            unchanged && draft.planStartOriginal
              ? draft.planStartOriginal.zone
              : draft.planZone,
        };
      }

      // Resolve extra execution plans
      const extra_plans: TodoPlanSlot[] = [];
      if (plan) {
        for (let idx = 0; idx < draft.extraPlans.length; idx++) {
          const item = draft.extraPlans[idx];
          if (!item) continue;
          const sRes = await resolveLocalTime({
            io,
            local: item.start.value,
            timeZone: item.zone,
            original: item.start.original,
            choice: item.start.choice,
            label: `执行时段 ${idx + 2} 开始时间`,
          });
          if (!sRes.ok) {
            patchExtra(item.id, (prev) => ({
              ...prev,
              start: { ...prev.start, choice: sRes.choice },
            }));
            setLocalError(sRes.message);
            return;
          }
          const eRes = await resolveLocalTime({
            io,
            local: item.end.value,
            timeZone: item.zone,
            original: item.end.original,
            choice: item.end.choice,
            label: `执行时段 ${idx + 2} 结束时间`,
          });
          if (!eRes.ok) {
            patchExtra(item.id, (prev) => ({
              ...prev,
              end: { ...prev.end, choice: eRes.choice },
            }));
            setLocalError(eRes.message);
            return;
          }
          const unchanged =
            sRes.instant === item.start.original?.at &&
            eRes.instant === item.end.original?.at;
          extra_plans.push({
            start_at: sRes.instant,
            end_at: eRes.instant,
            time_zone: unchanged && item.savedZone ? item.savedZone : item.zone,
          });
        }
      }

      // Resolve completion instant
      let completed_at: string | null = null;
      if (draft.completed && draft.completedAtLocal) {
        const cRes = await resolveLocalTime({
          io,
          local: draft.completedAtLocal,
          timeZone: draft.completedZone,
          original: draft.completedOriginal,
          choice: draft.completedChoice,
          label: "完成时间",
        });
        if (!cRes.ok) {
          patch({ completedChoice: cRes.choice });
          setLocalError(cRes.message);
          return;
        }
        completed_at = cRes.instant;
      }

      Object.assign(body, {
        title: draft.title,
        relations,
        deadline,
        plan,
        extra_plans,
        completed: draft.completed,
        completed_at,
      });

      onSetPreparing(false);
      onCommit(
        editing ? `/todos/${editing.id}` : "/todos",
        editing ? "PATCH" : "POST",
        body,
      );
    } catch (error) {
      setLocalError(timeErrorMessage(error));
    } finally {
      onSetPreparing(false);
    }
  };

  const handleToggleSkip = () => {
    if (!editing?.source || editing.completed || formLocked || offline) return;
    onCommit(
      `/todos/${editing.id}`,
      "PATCH",
      {
        request_id: crypto.randomUUID(),
        base_version: editing.version,
        skipped: !editing.skipped,
      },
      { keepOpenWithTodo: true },
    );
  };

  const handleConfirmDelete = () => {
    if (!editing || formLocked || offline) return;
    setDeleteOpen(false);
    onCommit(`/todos/${editing.id}`, "DELETE", {
      request_id: crypto.randomUUID(),
      base_version: editing.version,
    });
  };

  const showCreateTabs =
    !editing &&
    !draft.defaults.parent_id &&
    !draft.defaults.primary_project_id;

  const contextLabel = draft.defaults.parent_id
    ? `新建子任务 · ${taskTitle(draft.defaults.parent_id)}`
    : draft.defaults.primary_project_id
      ? `主要归属 · ${projectTitle(draft.defaults.primary_project_id)}`
      : "";

  const quickRule = canQuickRepeat ? buildQuickRule() : null;
  const errorText = localError || externalError || "";

  return (
    <>
      <Dialog
        open={open}
        onOpenChange={(next) => {
          if (!next) onClose();
        }}
        title={editing ? "任务详情与编辑" : "新建任务"}
        titleId={titleId}
        className="w-[min(600px,calc(100vw-24px))]"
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
                <span>删除待办</span>
              </Button>
            ) : null}
            <span className="flex-1" />
            <Button variant="secondary" size="sm" onClick={onClose}>
              取消
            </Button>
            <Button
              type="submit"
              form="hub-todo-form"
              variant="primary"
              size="sm"
              disabled={formLocked || offline}
            >
              保存任务
            </Button>
          </div>
        }
      >
        <form
          id="hub-todo-form"
          onSubmit={(e) => void handleSubmit(e)}
          className="space-y-4"
        >
          {canGoBack ? (
            <Button
              variant="ghost"
              size="sm"
              disabled={formLocked}
              onClick={onBack}
              className="-ml-2 h-7 px-2 text-xs text-accent"
            >
              <ArrowLeft />
              <span>返回上一任务</span>
            </Button>
          ) : null}

          {editing ? (
            <details className="rounded-lg border border-line-subtle bg-input/40 px-3 py-2 text-xs">
              <summary className="cursor-pointer font-medium text-ink-secondary">
                版本与同步信息
              </summary>
              <p className="mt-1 text-ink-muted tabular-nums">
                待办 {editing.id} · 服务器版本 {editing.version}
              </p>
            </details>
          ) : null}

          {editing?.source ? (
            <div className="space-y-2 rounded-xl border border-accent/30 bg-accent-soft/35 p-3 text-xs">
              <p className="leading-relaxed text-[#cfd6ff]">
                ↻ 重复待办 · 原发生日期 {editing.source.nominal_date} ·{" "}
                {editing.skipped
                  ? "这一次已跳过，可恢复为未完成。"
                  : "这一次独立保存；改期、完成或编辑均不改变其他次。"}
              </p>
              <div className="flex flex-wrap gap-2">
                <Button
                  variant="outline"
                  size="sm"
                  disabled={formLocked}
                  onClick={() => onOpenSourceSeries(editing.source!.series_id)}
                >
                  查看重复规则
                </Button>
                <Button
                  variant="outline"
                  size="sm"
                  disabled={formLocked || offline || editing.completed}
                  onClick={handleToggleSkip}
                >
                  {editing.skipped ? "恢复这一次为未完成" : "跳过这一次"}
                </Button>
              </div>
              <p className="text-[11px] text-ink-muted">
                跳过／恢复只改变已保存任务的状态，不保存当前表单修改。已完成项须先保存为未完成再跳过；已跳过项须先恢复再完成。
              </p>
            </div>
          ) : null}

          {showCreateTabs ? (
            <div
              role="group"
              aria-label="新建类型"
              className="grid grid-cols-3 gap-1 rounded-lg border border-line-subtle bg-input p-1"
            >
              <button
                type="button"
                disabled={formLocked}
                aria-pressed={false}
                onClick={() => onSwitchToEvent(draft, false)}
                className="cursor-pointer rounded-md py-1.5 text-xs font-medium text-ink-secondary transition-colors hover:text-ink disabled:opacity-45"
              >
                活动
              </button>
              <button
                type="button"
                disabled={formLocked}
                aria-pressed={true}
                className="cursor-pointer rounded-md bg-elevated py-1.5 text-xs font-medium text-ink shadow-sm disabled:opacity-45"
              >
                任务
              </button>
              <button
                type="button"
                disabled={formLocked}
                aria-pressed={false}
                onClick={() => onSwitchToEvent(draft, true)}
                className="cursor-pointer rounded-md py-1.5 text-xs font-medium text-ink-secondary transition-colors hover:text-ink disabled:opacity-45"
              >
                关键节点
              </button>
            </div>
          ) : null}

          {contextLabel ? (
            <p className="text-xs font-medium text-accent">{contextLabel}</p>
          ) : null}

          <div>
            <label htmlFor="hub-todo-title" className="sr-only">
              任务标题
            </label>
            <Input
              id="hub-todo-title"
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

          {draft.planZone !== calendarZone && draft.planKind === "timed" ? (
            <p className="text-xs text-warning">当前表单使用 {draft.planZone}</p>
          ) : null}

          {/* First execution plan */}
          {draft.planKind !== "none" ? (
            <div className="space-y-2.5 rounded-xl border border-line-subtle bg-input/55 p-3">
              <div className="grid grid-cols-[44px_minmax(0,1fr)] items-center gap-2">
                <label
                  htmlFor="hub-todo-plan-start-date"
                  className="text-xs font-medium text-ink-secondary"
                >
                  {isRecurring ? "首次" : "日期"}
                </label>
                <div className="flex flex-wrap items-center gap-2">
                  <input
                    id="hub-todo-plan-start-date"
                    type="date"
                    required
                    min="1900-01-01"
                    max="9998-12-31"
                    disabled={formLocked}
                    value={draft.planStartDate}
                    onChange={(e) => handlePlanStartDateChange(e.target.value)}
                    className="h-9 min-w-[140px] flex-1 rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
                  />
                  {draft.planKind === "timed" ? (
                    <div className="flex items-center gap-1.5">
                      <input
                        type="time"
                        required
                        step={draft.planStartHasSeconds ? 1 : 60}
                        disabled={formLocked}
                        aria-label="开始时间"
                        value={draft.planStartClock}
                        onChange={(e) => handlePlanStartClockChange(e.target.value)}
                        className="h-9 rounded-lg border border-line bg-input px-2 text-xs text-ink tabular-nums disabled:opacity-45"
                      />
                      <span aria-hidden="true" className="text-ink-muted">
                        –
                      </span>
                      <input
                        type="time"
                        required
                        step={draft.planEndHasSeconds ? 1 : 60}
                        disabled={formLocked}
                        aria-label="结束时间"
                        value={draft.planEndClock}
                        onChange={(e) => handlePlanEndClockChange(e.target.value)}
                        className="h-9 rounded-lg border border-line bg-input px-2 text-xs text-ink tabular-nums disabled:opacity-45"
                      />
                    </div>
                  ) : !isRecurring ? (
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={formLocked}
                      onClick={() =>
                        patch({
                          planKind: "timed",
                          planStartChoice: null,
                          planEndChoice: null,
                        })
                      }
                    >
                      添加时间
                    </Button>
                  ) : null}
                </div>
              </div>

              {draft.planKind === "timed" && draft.planExplicitEnd ? (
                <div className="grid grid-cols-[44px_minmax(0,1fr)] items-center gap-2">
                  <label
                    htmlFor="hub-todo-plan-last-date"
                    className="text-xs font-medium text-ink-secondary"
                  >
                    结束日
                  </label>
                  <input
                    id="hub-todo-plan-last-date"
                    type="date"
                    required
                    min={draft.planStartDate}
                    max="9998-12-31"
                    disabled={formLocked}
                    value={draft.planLastDate}
                    onChange={(e) =>
                      patch({
                        planAutoDuration: 0,
                        planExplicitEnd: true,
                        planLastDate: e.target.value,
                        planEndChoice: null,
                      })
                    }
                    className="h-9 rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
                  />
                </div>
              ) : null}

              {draft.planKind === "timed" ? (
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-ink-secondary">
                    <input
                      type="checkbox"
                      checked={false}
                      disabled={formLocked}
                      onChange={() =>
                        patch({
                          planKind: "all_day",
                          planStartChoice: null,
                          planEndChoice: null,
                        })
                      }
                      className="size-3.5 rounded accent-[#8b95ff]"
                    />
                    <span>全天</span>
                  </label>
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={formLocked}
                    onClick={() =>
                      patch({
                        planExplicitEnd: !draft.planExplicitEnd,
                        planAutoDuration: 0,
                        planLastDate: draft.planStartDate,
                        planEndChoice: null,
                      })
                    }
                    className="h-7 px-2 text-xs text-accent"
                  >
                    {draft.planExplicitEnd ? "同日" : "跨日"}
                  </Button>
                </div>
              ) : null}

              {draft.planKind === "timed" && draft.planStartChoice ? (
                <Select
                  aria-label="计划开始时间歧义偏移选择"
                  disabled={formLocked}
                  value={draft.planStartChoice.value}
                  placeholder="请选择明确偏移…"
                  options={draft.planStartChoice.options}
                  onValueChange={(value) =>
                    patch({
                      planStartChoice: draft.planStartChoice
                        ? { ...draft.planStartChoice, value }
                        : null,
                    })
                  }
                />
              ) : null}

              {draft.planKind === "timed" && draft.planEndChoice ? (
                <Select
                  aria-label="计划结束时间歧义偏移选择"
                  disabled={formLocked}
                  value={draft.planEndChoice.value}
                  placeholder="请选择明确偏移…"
                  options={draft.planEndChoice.options}
                  onValueChange={(value) =>
                    patch({
                      planEndChoice: draft.planEndChoice
                        ? { ...draft.planEndChoice, value }
                        : null,
                    })
                  }
                />
              ) : null}

              <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line-subtle/60 pt-2">
                {canQuickRepeat ? (
                  <div className="flex min-w-0 flex-1 items-center gap-2">
                    <Select
                      aria-label="任务重复"
                      disabled={formLocked}
                      value={draft.quickRepeat.frequency}
                      options={[
                        { value: "", label: "不重复" },
                        { value: "daily", label: "每天" },
                        { value: "weekly", label: "每周" },
                        { value: "monthly", label: "每月" },
                        { value: "yearly", label: "每年" },
                      ]}
                      onValueChange={(value) => {
                        const freq = value as "" | RecurrenceFrequency;
                        const synced = syncWeeklyAnchorDate({
                          newDate: draft.planStartDate,
                          isWeekly: freq === "weekly",
                          suggested: true,
                          currentDays: [],
                        });
                        patchRepeat({
                          frequency: freq,
                          interval: "1",
                          weekdays: freq === "weekly" ? synced.weekdays : [],
                          anchor: draft.planStartDate,
                          suggested: true,
                        });
                      }}
                      className="w-32 shrink-0"
                    />
                    {quickRule ? (
                      <span className="truncate text-[11px] text-accent">
                        {ruleSummary(quickRule)}
                      </span>
                    ) : null}
                  </div>
                ) : (
                  <span />
                )}

                {!isRecurring ? (
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={formLocked}
                    onClick={handleRemoveFirstPlan}
                    className="h-7 px-2 text-xs text-ink-secondary hover:text-danger"
                  >
                    {draft.planKind === "timed" ? "移除此时段" : "移除日期"}
                  </Button>
                ) : null}
              </div>

              {canQuickRepeat && isRecurring ? (
                <div className="space-y-2 border-t border-line-subtle/60 pt-2">
                  {draft.quickRepeat.frequency === "weekly" ? (
                    <div className="flex flex-wrap gap-1.5">
                      {WEEKDAY_LABELS.map((label, idx) => {
                        const dayNum = idx + 1;
                        const checked =
                          draft.quickRepeat.weekdays.includes(dayNum);
                        return (
                          <label
                            key={dayNum}
                            className={cn(
                              "inline-flex cursor-pointer items-center gap-1 rounded-md border px-2 py-1 text-xs transition-colors",
                              checked
                                ? "border-accent/55 bg-accent-soft text-[#d4daff]"
                                : "border-line bg-surface text-ink-secondary hover:border-line-strong",
                            )}
                          >
                            <input
                              type="checkbox"
                              checked={checked}
                              disabled={formLocked}
                              onChange={() => {
                                const res = toggleWeeklyDay({
                                  currentDays: draft.quickRepeat.weekdays,
                                  suggested: draft.quickRepeat.suggested,
                                  toggledDay: dayNum,
                                  anchorDate:
                                    draft.quickRepeat.anchor ||
                                    draft.planStartDate,
                                });
                                patch({
                                  planStartDate: res.alignedDate,
                                  quickRepeat: {
                                    ...draft.quickRepeat,
                                    weekdays: res.weekdays,
                                    suggested: res.suggested,
                                  },
                                });
                              }}
                              className="sr-only"
                            />
                            <span>周{label}</span>
                          </label>
                        );
                      })}
                    </div>
                  ) : null}

                  <details
                    open={draft.quickRepeat.optionsOpen}
                    onToggle={(e) =>
                      patchRepeat({
                        optionsOpen: (e.currentTarget as HTMLDetailsElement)
                          .open,
                      })
                    }
                    className="space-y-2"
                  >
                    <summary className="cursor-pointer text-xs font-medium text-ink-secondary">
                      间隔与结束条件
                    </summary>
                    <div className="mt-2 grid grid-cols-1 gap-3 sm:grid-cols-2">
                      <Select
                        aria-label="间隔"
                        disabled={formLocked}
                        value={draft.quickRepeat.interval}
                        options={buildIntervalOptions(
                          draft.quickRepeat.frequency || "daily",
                          null,
                          draft.quickRepeat.interval,
                        )}
                        onValueChange={(value) =>
                          patchRepeat({ interval: value })
                        }
                      />
                      <Select
                        aria-label="结束条件"
                        disabled={formLocked}
                        value={draft.quickRepeat.ending}
                        options={[
                          { value: "never", label: "不结束" },
                          { value: "count", label: "指定次数" },
                          { value: "until", label: "指定日期（包含）" },
                        ]}
                        onValueChange={(value) => {
                          const ending = value as "never" | "count" | "until";
                          patchRepeat({
                            ending,
                            until:
                              ending === "until" &&
                              draft.quickRepeat.until < draft.planStartDate
                                ? draft.planStartDate
                                : draft.quickRepeat.until,
                          });
                        }}
                      />
                    </div>
                    {draft.quickRepeat.ending === "count" ? (
                      <div className="mt-2 space-y-1">
                        <label className="text-xs text-ink-secondary">
                          总次数（包含首次）
                        </label>
                        <Input
                          type="number"
                          min={1}
                          max={1000000}
                          required
                          disabled={formLocked}
                          value={draft.quickRepeat.count}
                          onChange={(e) =>
                            patchRepeat({ count: e.target.value })
                          }
                        />
                      </div>
                    ) : null}
                    {draft.quickRepeat.ending === "until" ? (
                      <div className="mt-2 space-y-1">
                        <label className="text-xs text-ink-secondary">
                          最后发生日期
                        </label>
                        <input
                          type="date"
                          required
                          min={draft.planStartDate}
                          max="9998-12-31"
                          disabled={formLocked}
                          value={draft.quickRepeat.until}
                          onChange={(e) =>
                            patchRepeat({ until: e.target.value })
                          }
                          className="h-9 w-full rounded-lg border border-line bg-input px-3 text-xs text-ink tabular-nums"
                        />
                      </div>
                    ) : null}
                  </details>
                  <p className="text-[11px] text-ink-muted">
                    每次默认当天截止。具体时段可在单次任务中添加。
                  </p>
                </div>
              ) : null}
            </div>
          ) : (
            <Button
              variant="outline"
              size="sm"
              disabled={formLocked}
              onClick={() => patch({ planKind: "all_day" })}
            >
              <Plus />
              <span>添加日期</span>
            </Button>
          )}

          {/* Deadline */}
          {!isRecurring ? (
            draft.deadlineKind === "none" ? (
              <Button
                variant="outline"
                size="sm"
                disabled={formLocked}
                onClick={() =>
                  patch({
                    deadlineKind: "date",
                    deadlineDate:
                      draft.planKind === "none"
                        ? draft.deadlineDate
                        : draft.planStartDate,
                  })
                }
              >
                <Plus />
                <span>添加截止时间</span>
              </Button>
            ) : (
              <div className="space-y-2 rounded-xl border border-line-subtle bg-input/55 p-3">
                <div className="grid grid-cols-[44px_120px_minmax(0,1fr)] items-center gap-2">
                  <label className="text-xs font-medium text-ink-secondary">
                    截止
                  </label>
                  <Select
                    aria-label="截止类型"
                    disabled={formLocked}
                    value={draft.deadlineKind}
                    options={[
                      { value: "none", label: "移除截止" },
                      { value: "date", label: "仅日期" },
                      { value: "instant", label: "具体时间" },
                    ]}
                    onValueChange={(value) => {
                      const nextKind = value as "none" | "date" | "instant";
                      if (nextKind === "instant" && draft.deadlineDate) {
                        const tPart =
                          draft.deadlineLocal.split("T")[1] || "17:00:00";
                        patch({
                          deadlineKind: "instant",
                          deadlineLocal: `${draft.deadlineDate}T${tPart}`,
                          deadlineChoice: null,
                        });
                      } else if (nextKind === "date" && draft.deadlineLocal) {
                        patch({
                          deadlineKind: "date",
                          deadlineDate: draft.deadlineLocal.slice(0, 10),
                          deadlineChoice: null,
                        });
                      } else {
                        patch({ deadlineKind: nextKind, deadlineChoice: null });
                      }
                    }}
                  />
                  {draft.deadlineKind === "date" ? (
                    <input
                      type="date"
                      required
                      min="1900-01-01"
                      max="9998-12-31"
                      disabled={formLocked}
                      aria-label="截止日期"
                      value={draft.deadlineDate}
                      onChange={(e) => patch({ deadlineDate: e.target.value })}
                      className="h-9 w-full rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
                    />
                  ) : (
                    <input
                      type="datetime-local"
                      required
                      step={1}
                      disabled={formLocked}
                      aria-label="截止时间"
                      value={draft.deadlineLocal}
                      onChange={(e) =>
                        patch({
                          deadlineLocal: e.target.value,
                          deadlineOriginal: null,
                          deadlineChoice: null,
                        })
                      }
                      className="h-9 w-full rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
                    />
                  )}
                </div>
                {draft.deadlineKind === "instant" && draft.deadlineChoice ? (
                  <Select
                    aria-label="截止时间歧义偏移选择"
                    disabled={formLocked}
                    value={draft.deadlineChoice.value}
                    placeholder="请选择明确偏移…"
                    options={draft.deadlineChoice.options}
                    onValueChange={(value) =>
                      patch({
                        deadlineChoice: draft.deadlineChoice
                          ? { ...draft.deadlineChoice, value }
                          : null,
                      })
                    }
                  />
                ) : null}
              </div>
            )
          ) : null}

          {/* Primary group */}
          <div className="flex flex-wrap items-center gap-2">
            <label
              htmlFor="hub-todo-primary-project"
              className="w-[44px] shrink-0 text-xs font-medium text-ink-secondary"
            >
              分组
            </label>
            <div className="min-w-[160px] flex-1">
              <Select
                id="hub-todo-primary-project"
                disabled={formLocked}
                value={draft.primaryProjectId}
                options={primaryProjectOptions}
                onValueChange={(value) => patch({ primaryProjectId: value })}
              />
            </div>
            {draft.primaryProjectId ? (
              <Button
                variant="outline"
                size="sm"
                disabled={formLocked}
                onClick={() => onOpenPrimaryProject(draft.primaryProjectId, draft)}
              >
                <FolderOpen />
                <span>查看分组</span>
              </Button>
            ) : null}
          </div>

          {/* Advanced section: completion, extra slots, relations/subtasks */}
          <details
            open={draft.advancedOpen}
            onToggle={(e) =>
              patch({
                advancedOpen: (e.currentTarget as HTMLDetailsElement).open,
              })
            }
            className="space-y-3 rounded-xl border border-line-subtle bg-input/40 p-3"
          >
            <summary className="cursor-pointer text-xs font-medium text-ink-secondary hover:text-ink">
              {isRecurring ? "关联与子任务" : "完成状态、更多时段与子任务"}
            </summary>

            {!isRecurring ? (
              <div className="mt-3 space-y-2">
                <label className="inline-flex cursor-pointer items-center gap-2 text-xs font-medium text-ink">
                  <input
                    type="checkbox"
                    checked={draft.completed}
                    disabled={formLocked || Boolean(editing?.skipped)}
                    onChange={(e) => handleCompletedToggle(e.target.checked)}
                    className="size-3.5 rounded accent-[#8b95ff]"
                  />
                  <span>已完成</span>
                </label>

                {draft.completed ? (
                  <div className="space-y-2 rounded-lg border border-line-subtle bg-surface/60 p-2.5">
                    <label
                      htmlFor="hub-todo-completed-at"
                      className="text-xs text-ink-secondary"
                    >
                      完成时间（可留空）
                    </label>
                    <input
                      id="hub-todo-completed-at"
                      type="datetime-local"
                      step={1}
                      disabled={formLocked}
                      value={draft.completedAtLocal}
                      onChange={(e) =>
                        patch({
                          completedAtLocal: e.target.value,
                          completedOriginal: null,
                          completedChoice: null,
                        })
                      }
                      className="h-9 w-full rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
                    />
                    {draft.completedChoice ? (
                      <Select
                        aria-label="完成时间歧义偏移选择"
                        disabled={formLocked}
                        value={draft.completedChoice.value}
                        placeholder="请选择明确偏移…"
                        options={draft.completedChoice.options}
                        onValueChange={(value) =>
                          patch({
                            completedChoice: draft.completedChoice
                              ? { ...draft.completedChoice, value }
                              : null,
                          })
                        }
                      />
                    ) : null}
                    <p className="text-[11px] leading-relaxed text-ink-muted">
                      新勾选完成时预填当前时间，可改为实际完成时间。旧记录没有完成时间时保留空白，表示未记录。取消完成会清除完成时间；计划与截止保持独立。
                    </p>
                  </div>
                ) : null}
              </div>
            ) : null}

            {/* Relations & subtasks */}
            <details
              open={draft.relationsOpen}
              onToggle={(e) =>
                patch({
                  relationsOpen: (e.currentTarget as HTMLDetailsElement).open,
                })
              }
              className="mt-3 space-y-2.5 rounded-lg border border-line-subtle bg-surface/50 p-3"
            >
              <summary className="cursor-pointer text-xs font-medium text-ink-secondary">
                项目归属、关联与子任务
              </summary>

              <div className="mt-2.5 space-y-1.5">
                <label className="text-xs font-medium text-ink-secondary">
                  父任务
                </label>
                <div className="flex flex-wrap gap-2">
                  <div className="min-w-[160px] flex-1">
                    <Select
                      aria-label="父任务"
                      disabled={formLocked}
                      value={draft.parentId}
                      options={parentTaskOptions}
                      onValueChange={(value) => patch({ parentId: value })}
                    />
                  </div>
                  {draft.parentId ? (
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={formLocked}
                      onClick={() => onOpenParent(draft.parentId, draft)}
                    >
                      查看父任务
                    </Button>
                  ) : null}
                </div>
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor="hub-todo-project-search"
                  className="text-xs font-medium text-ink-secondary"
                >
                  查找关联项目／时期（{draft.projectIds.length}/100）
                </label>
                <Input
                  id="hub-todo-project-search"
                  type="search"
                  autoComplete="off"
                  disabled={formLocked}
                  value={draft.projectSearch}
                  placeholder="筛选项目或时期名称…"
                  onChange={(e) => patch({ projectSearch: e.target.value })}
                />
                <div className="max-h-40 space-y-1 overflow-y-auto rounded-lg border border-line-subtle bg-input/60 p-2">
                  {filteredLinkChoices.length === 0 ? (
                    <p className="py-2 text-center text-xs text-ink-muted">
                      暂无项目／时期，可先从日程页新建。
                    </p>
                  ) : (
                    filteredLinkChoices.map((p) => {
                      const checked = draft.projectIds.includes(p.id);
                      return (
                        <label
                          key={p.id}
                          className="flex cursor-pointer items-center gap-2 rounded-md px-2 py-1 text-xs text-ink hover:bg-surface-hover"
                        >
                          <input
                            type="checkbox"
                            checked={checked}
                            disabled={
                              formLocked ||
                              (!checked && draft.projectIds.length >= 100)
                            }
                            onChange={(e) => {
                              const next = e.target.checked
                                ? [...draft.projectIds, p.id]
                                : draft.projectIds.filter((id) => id !== p.id);
                              patch({ projectIds: next });
                            }}
                            className="size-3.5 rounded accent-[#8b95ff]"
                          />
                          <span className="truncate">
                            {p.data!.title} ·{" "}
                            {p.data!.kind === "period" ? "时期" : "项目"}
                          </span>
                        </label>
                      );
                    })
                  )}
                </div>
                <p className="text-[11px] leading-relaxed text-ink-muted">
                  关联只引用同一任务。移动父任务或归属不会继承或改变日期、完成状态。父子独立完成；删除前须先移动或解除子任务。
                </p>
              </div>

              {editing ? (
                <div className="space-y-2 border-t border-line-subtle pt-2">
                  <div className="flex items-center justify-between">
                    <h4 className="text-xs font-medium text-ink-secondary">
                      直接子任务 · {directChildren.length} 项
                    </h4>
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={formLocked || offline}
                      onClick={() => onNewSubtask(editing.id, draft)}
                    >
                      <Plus />
                      <span>新建子任务</span>
                    </Button>
                  </div>
                  {directChildren.length > 0 ? (
                    <div className="space-y-1">
                      {directChildren.map((child) => (
                        <button
                          key={child.id}
                          type="button"
                          disabled={formLocked}
                          onClick={() => onOpenChild(child.id, draft)}
                          className="block w-full cursor-pointer rounded-md border border-line-subtle bg-input px-2.5 py-1.5 text-left text-xs text-ink transition-colors hover:border-line-strong hover:bg-surface-hover"
                        >
                          {child.completed ? "☑ " : "☐ "}
                          {child.title}
                        </button>
                      ))}
                    </div>
                  ) : null}
                </div>
              ) : null}
            </details>

            {/* Extra execution plans */}
            {!isRecurring && draft.planKind !== "none" ? (
              <div className="mt-3 space-y-2.5 border-t border-line-subtle pt-3">
                {draft.extraPlans.map((slot, index) => (
                  <fieldset
                    key={slot.id}
                    className="space-y-2 rounded-lg border border-line-subtle bg-surface/60 p-3"
                  >
                    <legend className="px-1 text-xs font-medium text-ink-secondary">
                      执行时段 {index + 2}
                    </legend>
                    <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                      <div className="space-y-1">
                        <label className="text-[11px] text-ink-muted">
                          开始时间
                        </label>
                        <input
                          type="datetime-local"
                          step={1}
                          required
                          disabled={formLocked}
                          value={slot.start.value}
                          onChange={(e) =>
                            patchExtra(slot.id, (prev) => ({
                              ...prev,
                              start: {
                                value: e.target.value,
                                original: null,
                                choice: null,
                              },
                            }))
                          }
                          className="h-9 w-full rounded-lg border border-line bg-input px-2 text-xs text-ink tabular-nums disabled:opacity-45"
                        />
                        {slot.start.choice ? (
                          <Select
                            aria-label={`执行时段 ${index + 2} 开始时间歧义偏移选择`}
                            disabled={formLocked}
                            value={slot.start.choice.value}
                            placeholder="请选择明确偏移…"
                            options={slot.start.choice.options}
                            onValueChange={(value) =>
                              patchExtra(slot.id, (prev) => ({
                                ...prev,
                                start: {
                                  ...prev.start,
                                  choice: prev.start.choice
                                    ? { ...prev.start.choice, value }
                                    : null,
                                },
                              }))
                            }
                          />
                        ) : null}
                      </div>
                      <div className="space-y-1">
                        <label className="text-[11px] text-ink-muted">
                          结束时间
                        </label>
                        <input
                          type="datetime-local"
                          step={1}
                          required
                          disabled={formLocked}
                          value={slot.end.value}
                          onChange={(e) =>
                            patchExtra(slot.id, (prev) => ({
                              ...prev,
                              end: {
                                value: e.target.value,
                                original: null,
                                choice: null,
                              },
                            }))
                          }
                          className="h-9 w-full rounded-lg border border-line bg-input px-2 text-xs text-ink tabular-nums disabled:opacity-45"
                        />
                        {slot.end.choice ? (
                          <Select
                            aria-label={`执行时段 ${index + 2} 结束时间歧义偏移选择`}
                            disabled={formLocked}
                            value={slot.end.choice.value}
                            placeholder="请选择明确偏移…"
                            options={slot.end.choice.options}
                            onValueChange={(value) =>
                              patchExtra(slot.id, (prev) => ({
                                ...prev,
                                end: {
                                  ...prev.end,
                                  choice: prev.end.choice
                                    ? { ...prev.end.choice, value }
                                    : null,
                                },
                              }))
                            }
                          />
                        ) : null}
                      </div>
                    </div>
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={formLocked}
                      onClick={() =>
                        patch({
                          extraPlans: draft.extraPlans.filter(
                            (x) => x.id !== slot.id,
                          ),
                        })
                      }
                      className="h-7 px-2 text-xs text-ink-secondary hover:text-danger"
                    >
                      移除此时段
                    </Button>
                  </fieldset>
                ))}

                <div className="flex flex-wrap items-center justify-between gap-2">
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={
                      formLocked || draft.extraPlans.length >= MAX_EXTRA_PLANS
                    }
                    onClick={handleAddExtraPlan}
                  >
                    <Plus />
                    <span>添加执行时段</span>
                  </Button>
                  <span className="text-[11px] text-ink-muted tabular-nums">
                    共 {draft.extraPlans.length + 1} 个执行时段，最多 32 个。
                  </span>
                </div>
                <p className="text-[11px] text-ink-muted">
                  每个时段都显示在日历，移除一个时段保留其他时段。
                </p>
              </div>
            ) : null}
          </details>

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
              onClick={() => onReload(editing.id)}
            >
              载入最新版本（替换当前表单）
            </Button>
          ) : null}
        </form>
      </Dialog>

      <AlertDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title="永久删除待办？"
        description="将永久删除该任务。如果任务仍有直接子任务，需先移动或解除父子关系后再删除。"
        confirmLabel="确认永久删除"
        destructive
        busy={busy}
        onConfirm={handleConfirmDelete}
      />
    </>
  );
}
