import {
  ChevronLeft,
  ChevronRight,
  Plus,
  RotateCw,
  Trash2,
} from "lucide-react";
import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { StatusBanner } from "@/components/ui/toast";
import type { Todo, WorkspaceIO } from "@/core/types";
import { cn } from "@/lib/utils";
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
  TodoSeriesData,
  TodoSeriesDetailResponse,
  TodoSeriesListResponse,
  TodoSeriesSnapshot,
} from "./types";
import {
  safeInteger,
  timeErrorMessage,
  timeFailure,
  validateTodoSeries,
} from "./validation";

type ActiveSeriesSnapshot = TodoSeriesSnapshot & { data: TodoSeriesData };

interface SeriesFormState {
  editing: ActiveSeriesSnapshot | null;
  ruleLocked: boolean;
  createId: string;
  title: string;
  startDate: string;
  frequency: RecurrenceFrequency;
  interval: string;
  ending: "never" | "count" | "until";
  count: string;
  until: string;
  weekdays: number[];
  weeklyAnchor: string;
  weeklySuggested: boolean;
  parentId: string;
  primaryProjectId: string;
  projectIds: string[];
  endDate: string;
}

function createFormState(
  series: ActiveSeriesSnapshot | null,
  locked: boolean,
  defaultDate: string,
): SeriesFormState {
  const data = series?.data;
  const freq = data?.rule.frequency ?? "daily";
  const weekdays =
    freq === "weekly" && data?.rule.weekdays.length
      ? [...data.rule.weekdays]
      : [];
  const startDate = data?.start_date ?? defaultDate;
  return {
    editing: series,
    ruleLocked: locked,
    createId: `tr-${crypto.randomUUID()}`,
    title: data?.title ?? "",
    startDate,
    frequency: freq,
    interval: String(data?.rule.interval ?? 1),
    ending: data?.rule.ending.type ?? "never",
    count: String(data?.rule.ending.type === "count" ? data.rule.ending.count : 10),
    until: data?.rule.ending.type === "until" ? data.rule.ending.date : defaultDate,
    weekdays,
    weeklyAnchor: startDate,
    weeklySuggested: weekdays.length === 0,
    parentId: data?.relations?.parent_id ?? "",
    primaryProjectId: data?.relations?.primary_project_id ?? "",
    projectIds: [...(data?.relations?.project_ids ?? [])],
    endDate: data?.ended_on ?? defaultDate,
  };
}

export interface TodoSeriesDialogProps {
  open: boolean;
  initialSeriesId: string | null;
  defaultDate: string;
  io: WorkspaceIO;
  projects: ProjectSnapshot[];
  allTasks: Todo[];
  busy: boolean;
  isPendingWrite: boolean;
  offline: boolean;
  reloadNonce: number;
  lastSavedSeriesId: string | null;
  lastSavedDeleted: boolean;
  conflictVisible: boolean;
  externalError: string | null;
  onClose: () => void;
  onEnsureDirectory: () => Promise<void>;
  onCommit: (
    path: string,
    method: "POST" | "PUT" | "DELETE",
    body: Record<string, unknown>,
  ) => void;
  onRetryPending: () => void;
}

export function TodoSeriesDialog({
  open,
  initialSeriesId,
  defaultDate,
  io,
  projects,
  allTasks,
  busy,
  isPendingWrite,
  offline,
  reloadNonce,
  lastSavedSeriesId,
  lastSavedDeleted,
  conflictVisible,
  externalError,
  onClose,
  onEnsureDirectory,
  onCommit,
  onRetryPending,
}: TodoSeriesDialogProps) {
  const titleId = useId();
  const [rows, setRows] = useState<ActiveSeriesSnapshot[]>([]);
  const [after, setAfter] = useState<string | null>(null);
  const [nextAfter, setNextAfter] = useState<string | null>(null);
  const [previous, setPrevious] = useState<(string | null)[]>([]);
  const [form, setForm] = useState<SeriesFormState | null>(null);
  const [loading, setLoading] = useState(false);
  const [localError, setLocalError] = useState("");
  const [endConfirmOpen, setEndConfirmOpen] = useState(false);
  const [deleteConfirmOpen, setDeleteConfirmOpen] = useState(false);
  const serialRef = useRef(0);
  const ensureDirectoryRef = useRef(onEnsureDirectory);
  useEffect(() => {
    ensureDirectoryRef.current = onEnsureDirectory;
  });

  const listSerial = useRef(0);
  const [listLoading, setListLoading] = useState(false);
  const appliedReload = useRef(reloadNonce);

  const loadList = useCallback(
    async (cursor: string | null) => {
      const own = io.session;
      if (!own) return;
      const ticket = ++listSerial.current;
      setListLoading(true);
      setLocalError("");
      try {
        const params = new URLSearchParams({ limit: "25" });
        if (cursor) params.set("after", cursor);
        const result = await io.api<TodoSeriesListResponse>(
          `/todo-series?${params}`,
        );
        result.todo_series.forEach((s) =>
          validateTodoSeries(s as unknown as Record<string, unknown>, safeInteger, timeFailure),
        );
        if (own !== io.session || ticket !== listSerial.current) return;
        setRows(result.todo_series);
        setNextAfter(result.has_more ? result.next_after : null);
      } catch (error) {
        if (own === io.session && ticket === listSerial.current) {
          setLocalError(timeErrorMessage(error));
        }
      } finally {
        if (ticket === listSerial.current) setListLoading(false);
      }
    },
    [io],
  );

  const loadOne = useCallback(
    async (id: string) => {
      const own = io.session;
      if (!own) return;
      const ticket = ++serialRef.current;
      setLoading(true);
      setLocalError("");
      try {
        const [result] = await Promise.all([
          io.api<TodoSeriesDetailResponse>(`/todo-series/${id}`),
          ensureDirectoryRef.current(),
        ]);
        validateTodoSeries(
          result.todo_series as unknown as Record<string, unknown>,
          safeInteger,
          timeFailure,
        );
        if (own !== io.session || ticket !== serialRef.current) return;
        setForm(
          createFormState(
            result.todo_series,
            result.rule_locked === true,
            defaultDate,
          ),
        );
      } catch (error) {
        if (own === io.session && ticket === serialRef.current) {
          setLocalError(timeErrorMessage(error));
        }
      } finally {
        if (ticket === serialRef.current) setLoading(false);
      }
    },
    [io, defaultDate],
  );

  useEffect(() => {
    if (!open || !io.session) return;
    queueMicrotask(() => {
      void (async () => {
        await Promise.all([loadList(null), ensureDirectoryRef.current()]);
        if (initialSeriesId) {
          await loadOne(initialSeriesId);
        }
      })();
    });
  }, [open, initialSeriesId, io.session, loadList, loadOne]);

  useEffect(() => {
    if (!open || appliedReload.current === reloadNonce) return;
    appliedReload.current = reloadNonce;
    queueMicrotask(() => {
      void (async () => {
        await loadList(after);
        if (lastSavedDeleted) {
          setForm(null);
        } else if (lastSavedSeriesId) {
          await loadOne(lastSavedSeriesId);
        }
      })();
    });
  }, [open, reloadNonce, lastSavedSeriesId, lastSavedDeleted, after, loadList, loadOne]);

  const locked = busy || listLoading || loading || isPendingWrite || !io.session;
  const errorText = localError || externalError || "";

  const patchForm = (partial: Partial<SeriesFormState>) => {
    setForm((prev) => (prev ? { ...prev, ...partial } : prev));
  };

  const handleSave = (event: FormEvent) => {
    event.preventDefault();
    if (!form || locked || offline) return;
    setLocalError("");
    if (!canSaveInterval(form.interval, form.editing?.data.rule.interval)) {
      setLocalError(timeErrorMessage(timeFailure("invalid_recurrence_interval")));
      return;
    }
    const ending =
      form.ending === "count"
        ? { type: "count" as const, count: Number(form.count) }
        : form.ending === "until"
          ? { type: "until" as const, date: form.until }
          : { type: "never" as const };
    const rule: RecurrenceRule = {
      frequency: form.frequency,
      interval: Number(form.interval),
      ending,
      weekdays: form.frequency === "weekly" ? [...form.weekdays] : [],
    };
    const project_ids = [...form.projectIds].sort();
    const relations =
      form.parentId || form.primaryProjectId || project_ids.length > 0
        ? {
            parent_id: form.parentId || null,
            primary_project_id: form.primaryProjectId || null,
            project_ids,
          }
        : null;
    const body: Record<string, unknown> = {
      request_id: crypto.randomUUID(),
      base_version: form.editing?.version ?? 0,
      data: {
        title: form.title,
        start_date: form.startDate,
        rule,
        relations,
        ended_on: form.editing?.data.ended_on ?? null,
      },
    };
    if (!form.editing) body.id = form.createId;
    onCommit(
      form.editing ? `/todo-series/${form.editing.id}` : "/todo-series",
      form.editing ? "PUT" : "POST",
      body,
    );
  };

  const handleConfirmEnd = () => {
    if (!form?.editing || locked || offline || form.editing.data.ended_on) return;
    setEndConfirmOpen(false);
    onCommit(`/todo-series/${form.editing.id}/end`, "POST", {
      request_id: crypto.randomUUID(),
      base_version: form.editing.version,
      date: form.endDate,
    });
  };

  const handleConfirmDelete = () => {
    if (!form?.editing || locked || offline) return;
    setDeleteConfirmOpen(false);
    onCommit(`/todo-series/${form.editing.id}`, "DELETE", {
      request_id: crypto.randomUUID(),
      base_version: form.editing.version,
    });
  };

  const parentOptions = [
    { value: "", label: "无父任务" },
    ...allTasks
      .filter((t) => !t.deleted)
      .map((t) => ({ value: t.id, label: t.title })),
  ];

  const primaryProjectOptions = [
    { value: "", label: "我的任务" },
    ...projects
      .filter((p) => !p.deleted && p.data)
      .map((p) => ({ value: p.id, label: p.data!.title })),
  ];

  const linkChoices = [
    ...projects.filter((p) => !p.deleted && p.data),
    ...(form?.projectIds ?? [])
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

  return (
    <>
      <Dialog
        open={open}
        onOpenChange={(next) => {
          if (!next) {
            serialRef.current++;
            listSerial.current++;
            onClose();
          }
        }}
        title="重复待办"
        description="规则只保存一份，每次发生独立处理。查看列表不会创建任务；明确打开、完成或跳过某次时才保存该次记录。"
        titleId={titleId}
        className="w-[min(700px,calc(100vw-24px))]"
        footer={
          <Button variant="secondary" size="sm" onClick={onClose}>
            关闭
          </Button>
        }
      >
        <div className="space-y-4">
          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant="primary"
              size="sm"
              disabled={locked || offline}
              onClick={() => setForm(createFormState(null, false, defaultDate))}
            >
              <Plus />
              <span>新建重复待办</span>
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={locked}
              onClick={() => void loadList(after)}
            >
              <RotateCw />
              <span>刷新系列</span>
            </Button>
          </div>

          <div className="max-h-48 space-y-1.5 overflow-y-auto rounded-xl border border-line-subtle bg-input/50 p-2">
            {rows.length === 0 ? (
              <p className="py-5 text-center text-xs text-ink-muted">
                {listLoading ? "正在加载…" : "此页没有重复待办系列。"}
              </p>
            ) : (
              rows.map((series) => {
                const active = form?.editing?.id === series.id;
                return (
                  <button
                    key={series.id}
                    type="button"
                    disabled={locked}
                    onClick={() => void loadOne(series.id)}
                    className={cn(
                      "flex w-full cursor-pointer flex-col gap-0.5 rounded-lg border px-3 py-2 text-left transition-colors disabled:opacity-45",
                      active
                        ? "border-accent/55 bg-accent-soft/45"
                        : "border-line-subtle bg-surface hover:border-line-strong hover:bg-surface-hover",
                    )}
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[13px] font-medium text-ink">
                        ↻ {series.data.title}
                      </span>
                      {series.data.ended_on ? (
                        <Badge variant="warning">
                          已结束于 {series.data.ended_on}
                        </Badge>
                      ) : null}
                    </div>
                    <span className="text-[11px] text-ink-muted tabular-nums">
                      {ruleSummary(series.data.rule)} · 自{" "}
                      {series.data.start_date}
                    </span>
                  </button>
                );
              })
            )}
          </div>

          <div className="flex items-center justify-between gap-2 text-xs text-ink-muted">
            <span className="tabular-nums">
              第 {previous.length + 1} 页 · {rows.length} 个系列
            </span>
            <div className="flex items-center gap-2">
              {previous.length > 0 ? (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={locked}
                  onClick={() => {
                    const prevCursor = previous[previous.length - 1] ?? null;
                    setPrevious((p) => p.slice(0, -1));
                    setAfter(prevCursor);
                    void loadList(prevCursor);
                  }}
                >
                  <ChevronLeft />
                  <span>上一页</span>
                </Button>
              ) : null}
              {nextAfter ? (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={locked}
                  onClick={() => {
                    setPrevious((p) => [...p, after]);
                    setAfter(nextAfter);
                    void loadList(nextAfter);
                  }}
                >
                  <span>下一页</span>
                  <ChevronRight />
                </Button>
              ) : null}
            </div>
          </div>

          {form ? (
            <form
              onSubmit={handleSave}
              className="space-y-4 rounded-xl border border-line-subtle bg-surface p-4"
            >
              <div>
                <h3 className="text-sm font-semibold text-ink">
                  {form.editing ? "编辑重复待办" : "新建重复待办"}
                </h3>
                <p className="mt-0.5 text-xs text-ink-muted tabular-nums">
                  {form.editing
                    ? `系列 ${form.editing.id} · 服务器版本 ${form.editing.version}`
                    : "保存规则不会创建所有未来任务。"}
                </p>
              </div>

              <div className="space-y-1">
                <label
                  htmlFor="hub-todo-repeat-title"
                  className="text-xs font-medium text-ink-secondary"
                >
                  任务标题
                </label>
                <Input
                  id="hub-todo-repeat-title"
                  autoFocus
                  required
                  autoComplete="off"
                  disabled={locked}
                  value={form.title}
                  onChange={(e) => patchForm({ title: e.target.value })}
                />
              </div>

              <fieldset
                disabled={locked || form.ruleLocked}
                className="space-y-3 rounded-lg border border-line-subtle bg-input/55 p-3"
              >
                <legend className="px-1 text-xs font-medium text-ink-secondary">
                  统一重复规则
                </legend>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                  <div className="space-y-1">
                    <label className="text-xs text-ink-muted">频率</label>
                    <Select
                      aria-label="频率"
                      disabled={locked || form.ruleLocked}
                      value={form.frequency}
                      options={[
                        { value: "daily", label: "每天" },
                        { value: "weekly", label: "每周" },
                        { value: "monthly", label: "每月" },
                        { value: "yearly", label: "每年" },
                      ]}
                      onValueChange={(value) => {
                        const freq = value as RecurrenceFrequency;
                        const synced = syncWeeklyAnchorDate({
                          newDate: form.startDate,
                          isWeekly: freq === "weekly",
                          suggested: true,
                          currentDays: [],
                        });
                        patchForm({
                          frequency: freq,
                          weekdays: freq === "weekly" ? synced.weekdays : [],
                          weeklyAnchor: form.startDate,
                          weeklySuggested: true,
                        });
                      }}
                    />
                  </div>
                  <div className="space-y-1">
                    <label className="text-xs text-ink-muted">间隔</label>
                    <Select
                      aria-label="间隔"
                      disabled={locked || form.ruleLocked}
                      value={form.interval}
                      options={buildIntervalOptions(
                        form.frequency,
                        form.editing?.data.rule.interval,
                        form.interval,
                      )}
                      onValueChange={(value) => patchForm({ interval: value })}
                    />
                  </div>
                  <div className="space-y-1">
                    <label className="text-xs text-ink-muted">结束条件</label>
                    <Select
                      aria-label="结束条件"
                      disabled={locked || form.ruleLocked}
                      value={form.ending}
                      options={[
                        { value: "never", label: "不结束" },
                        { value: "count", label: "指定次数" },
                        { value: "until", label: "指定日期（包含）" },
                      ]}
                      onValueChange={(value) =>
                        patchForm({
                          ending: value as "never" | "count" | "until",
                        })
                      }
                    />
                  </div>
                </div>

                {form.frequency === "weekly" ? (
                  <div className="flex flex-wrap gap-1.5">
                    {WEEKDAY_LABELS.map((label, idx) => {
                      const dayNum = idx + 1;
                      const checked = form.weekdays.includes(dayNum);
                      return (
                        <label
                          key={dayNum}
                          className={cn(
                            "inline-flex cursor-pointer items-center rounded-md border px-2 py-1 text-xs transition-colors",
                            checked
                              ? "border-accent/55 bg-accent-soft text-[#d4daff]"
                              : "border-line bg-surface text-ink-secondary hover:border-line-strong",
                            (locked || form.ruleLocked) &&
                              "cursor-not-allowed opacity-50",
                          )}
                        >
                          <input
                            type="checkbox"
                            checked={checked}
                            disabled={locked || form.ruleLocked}
                            onChange={() => {
                              const res = toggleWeeklyDay({
                                currentDays: form.weekdays,
                                suggested: form.weeklySuggested,
                                toggledDay: dayNum,
                                anchorDate: form.weeklyAnchor || form.startDate,
                              });
                              patchForm({
                                weekdays: res.weekdays,
                                weeklySuggested: res.suggested,
                                startDate: res.alignedDate,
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

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div className="space-y-1">
                    <label className="text-xs text-ink-muted">首次日期</label>
                    <input
                      type="date"
                      required
                      min="1900-01-01"
                      max="9998-12-31"
                      disabled={locked || form.ruleLocked}
                      value={form.startDate}
                      onChange={(e) => {
                        const synced = syncWeeklyAnchorDate({
                          newDate: e.target.value,
                          isWeekly: form.frequency === "weekly",
                          suggested: form.weeklySuggested,
                          currentDays: form.weekdays,
                        });
                        patchForm({
                          startDate: synced.alignedDate,
                          weeklyAnchor: synced.anchor,
                          weeklySuggested: synced.suggested,
                          weekdays: synced.weekdays,
                        });
                      }}
                      className="h-9 w-full rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
                    />
                  </div>
                  {form.ending === "count" ? (
                    <div className="space-y-1">
                      <label className="text-xs text-ink-muted">
                        总次数（包含起始）
                      </label>
                      <Input
                        type="number"
                        min={1}
                        max={1000000}
                        required
                        disabled={locked || form.ruleLocked}
                        value={form.count}
                        onChange={(e) => patchForm({ count: e.target.value })}
                      />
                    </div>
                  ) : form.ending === "until" ? (
                    <div className="space-y-1">
                      <label className="text-xs text-ink-muted">
                        最后发生日期
                      </label>
                      <input
                        type="date"
                        required
                        min={form.startDate}
                        max="9998-12-31"
                        disabled={locked || form.ruleLocked}
                        value={form.until}
                        onChange={(e) => patchForm({ until: e.target.value })}
                        className="h-9 w-full rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
                      />
                    </div>
                  ) : null}
                </div>
              </fieldset>

              {form.ruleLocked ? (
                <StatusBanner tone="warning" className="px-3 py-2 text-xs">
                  已有独立发生记录，起始与重复规则已锁定。标题与归属修改仅用于以后尚未建立的任务。
                </StatusBanner>
              ) : null}

              <fieldset className="space-y-2.5 rounded-lg border border-line-subtle bg-input/45 p-3">
                <legend className="px-1 text-xs font-medium text-ink-secondary">
                  新发生项的归属与关联
                </legend>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div className="space-y-1">
                    <label className="text-xs text-ink-muted">父任务</label>
                    <Select
                      aria-label="父任务"
                      disabled={locked}
                      value={form.parentId}
                      options={parentOptions}
                      onValueChange={(value) => patchForm({ parentId: value })}
                    />
                  </div>
                  <div className="space-y-1">
                    <label className="text-xs text-ink-muted">分组</label>
                    <Select
                      aria-label="分组"
                      disabled={locked}
                      value={form.primaryProjectId}
                      options={primaryProjectOptions}
                      onValueChange={(value) =>
                        patchForm({ primaryProjectId: value })
                      }
                    />
                  </div>
                </div>
                <div className="max-h-28 space-y-1 overflow-y-auto rounded-lg border border-line-subtle bg-input/60 p-2">
                  {linkChoices.length === 0 ? (
                    <p className="py-1 text-center text-xs text-ink-muted">
                      暂无项目／时期。
                    </p>
                  ) : (
                    linkChoices.map((p) => {
                      const checked = form.projectIds.includes(p.id);
                      return (
                        <label
                          key={p.id}
                          className="flex cursor-pointer items-center gap-2 rounded-md px-1.5 py-1 text-xs text-ink hover:bg-surface-hover"
                        >
                          <input
                            type="checkbox"
                            checked={checked}
                            disabled={locked}
                            onChange={(e) => {
                              const next = e.target.checked
                                ? [...form.projectIds, p.id]
                                : form.projectIds.filter((id) => id !== p.id);
                              patchForm({ projectIds: next });
                            }}
                            className="size-3.5 rounded accent-[#8b95ff]"
                          />
                          <span>{p.data!.title}</span>
                        </label>
                      );
                    })
                  )}
                </div>
              </fieldset>

              {form.editing ? (
                <div className="flex flex-wrap items-end gap-2 rounded-lg border border-line-subtle bg-input/45 p-3">
                  <div className="min-w-[160px] flex-1 space-y-1">
                    <label className="text-xs text-ink-muted">
                      停止产生新发生项的日期（当天仍保留）
                    </label>
                    <input
                      type="date"
                      disabled={locked || Boolean(form.editing.data.ended_on)}
                      value={form.endDate}
                      onChange={(e) => patchForm({ endDate: e.target.value })}
                      className="h-9 w-full rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
                    />
                  </div>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={
                      locked || offline || Boolean(form.editing.data.ended_on)
                    }
                    onClick={() => setEndConfirmOpen(true)}
                  >
                    {form.editing.data.ended_on ? "系列已结束" : "结束此系列"}
                  </Button>
                </div>
              ) : null}

              <div className="flex flex-wrap items-center gap-2 border-t border-line-subtle pt-3">
                {form.editing ? (
                  <Button
                    variant="destructive"
                    size="sm"
                    disabled={locked || offline}
                    onClick={() => setDeleteConfirmOpen(true)}
                  >
                    <Trash2 />
                    <span>删除系列</span>
                  </Button>
                ) : null}
                {conflictVisible && form.editing ? (
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={locked || offline}
                    onClick={() => void loadOne(form.editing!.id)}
                  >
                    载入最新系列
                  </Button>
                ) : null}
                <span className="flex-1" />
                <Button
                  type="submit"
                  variant="primary"
                  size="sm"
                  disabled={locked || offline}
                >
                  保存系列
                </Button>
              </div>
            </form>
          ) : null}

          {errorText ? (
            <StatusBanner tone="error" className="px-3 py-2 text-xs">
              {errorText}
            </StatusBanner>
          ) : null}

          {isPendingWrite ? (
            <Button
              variant="primary"
              size="sm"
              disabled={busy || offline}
              onClick={onRetryPending}
            >
              <RotateCw />
              <span>重试原请求</span>
            </Button>
          ) : null}
        </div>
      </Dialog>

      <AlertDialog
        open={endConfirmOpen}
        onOpenChange={setEndConfirmOpen}
        title="结束此重复待办系列？"
        description={`将在 ${form?.endDate ?? ""} 后停止产生新的未生成发生项（当天仍保留）。已经建立的任务、完成与跳过记录都会保留。`}
        confirmLabel="确认结束系列"
        busy={busy}
        onConfirm={handleConfirmEnd}
      />

      <AlertDialog
        open={deleteConfirmOpen}
        onOpenChange={setDeleteConfirmOpen}
        title="删除重复待办系列？"
        description="将移除后续未生成发生项，但保留全部已经建立的独立任务、完成与跳过记录。"
        confirmLabel="确认删除系列"
        destructive
        busy={busy}
        onConfirm={handleConfirmDelete}
      />
    </>
  );
}
