import { Check, Filter, Plus, Repeat, RotateCcw } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { Select } from "@/components/ui/select";
import { localTimestamp } from "@/core/preferences";
import type { Todo, TodoOccurrence } from "@/core/types";
import { cn } from "@/lib/utils";
import type { TimeDisplay } from "./dates";
import type {
  CalendarReference,
  TodoDueFilter,
  TodoPlanFilter,
  TodoStatusFilter,
} from "./types";

export interface TodosTabProps {
  todos: Todo[];
  occurrences: TodoOccurrence[];
  reference: CalendarReference | null;
  loaded: boolean;
  zone: string;
  statusFilter: TodoStatusFilter;
  dueFilter: TodoDueFilter;
  planFilter: TodoPlanFilter;
  includeRecurring: "true" | "false";
  controlsLocked: boolean;
  writeLocked: boolean;
  offline: boolean;
  time: TimeDisplay;
  projectTitle: (id: string) => string;
  taskTitle: (id: string) => string;
  onFilterChange: (next: {
    status: TodoStatusFilter;
    due: TodoDueFilter;
    plan: TodoPlanFilter;
    recurring: "true" | "false";
  }) => void;
  onOpenTodo: (id: string) => void;
  onQuickToggleTodo: (todo: Todo) => void;
  onOpenOccurrence: (item: TodoOccurrence) => void;
  onQuickCompleteOccurrence: (item: TodoOccurrence) => void;
  onNewTodo: () => void;
  onManageTodoSeries: () => void;
}

function statusText(todo: Todo): string {
  return (
    (todo.source ? "↻ " : "") +
    (todo.skipped ? "↷ 已跳过" : todo.completed ? "☑ 已完成" : "☐ 待办")
  );
}

export function TodosTab({
  todos,
  occurrences,
  reference,
  loaded,
  zone,
  statusFilter,
  dueFilter,
  planFilter,
  includeRecurring,
  controlsLocked,
  writeLocked,
  offline,
  time,
  projectTitle,
  taskTitle,
  onFilterChange,
  onOpenTodo,
  onQuickToggleTodo,
  onOpenOccurrence,
  onQuickCompleteOccurrence,
  onNewTodo,
  onManageTodoSeries,
}: TodosTabProps) {
  const [filtersOpen, setFiltersOpen] = useState(false);

  const planSummary = (todo: Todo): string => {
    const plan = todo.plan;
    if (!plan) return "未安排";
    if (plan.date) {
      return (
        `计划 ${plan.date} 全天` +
        (todo.extra_plans?.length ? ` · 另有 ${todo.extra_plans.length} 个时段` : "")
      );
    }
    return (
      `计划 ${time.slotLabel(plan, true)} · ${zone}` +
      (todo.extra_plans?.length ? ` · 共 ${todo.extra_plans.length + 1} 个时段` : "")
    );
  };

  const deadlineSummary = (todo: Todo): string => {
    const d = todo.deadline;
    if (!d) return "无截止信息";
    if (d.type === "date") return `截止 ${d.date}（包含当天）`;
    const local = time.parts(d.at);
    return `截止 ${local.date} ${local.time} · ${zone}`;
  };

  const completionSummary = (todo: Todo): string => {
    if (!todo.completed) return "";
    if (!todo.completed_at) return " · 完成时间未记录";
    const local = time.parts(todo.completed_at);
    return ` · 完成于 ${local.date} ${local.time} · ${zone}`;
  };

  const filterActive =
    statusFilter !== "all" ||
    dueFilter !== "all" ||
    planFilter !== "all" ||
    includeRecurring !== "true";

  const quickBlocked = writeLocked || offline;

  return (
    <div className="space-y-4">
      <Card className="p-3 sm:p-4">
        <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
          <div>
            <h2 className="text-base font-semibold tracking-tight text-ink">
              待办与子任务
            </h2>
            <p className="mt-0.5 text-xs text-ink-muted tabular-nums">
              {reference && loaded
                ? `分类依据：${reference.today} · ${reference.time_zone} · 服务器 ${localTimestamp(reference.as_of)}${
                    offline ? "（离线副本，分类依据未更新）" : ""
                  }`
                : "连接后取得服务器分类依据。"}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant={filterActive ? "subtle" : "outline"}
              size="sm"
              aria-expanded={filtersOpen}
              onClick={() => setFiltersOpen((prev) => !prev)}
            >
              <Filter />
              <span>{filterActive ? "筛选中" : "筛选待办"}</span>
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={controlsLocked}
              onClick={onManageTodoSeries}
            >
              <Repeat />
              <span>重复待办</span>
            </Button>
            <Button
              variant="primary"
              size="sm"
              disabled={quickBlocked}
              onClick={onNewTodo}
            >
              <Plus />
              <span>新建待办</span>
            </Button>
          </div>
        </div>

        {filtersOpen ? (
          <div className="mt-4 grid grid-cols-1 gap-3 border-t border-line-subtle pt-4 sm:grid-cols-2 lg:grid-cols-4">
            <div className="space-y-1">
              <label
                htmlFor="hub-todo-status"
                className="text-xs font-medium text-ink-secondary"
              >
                完成状态
              </label>
              <Select
                id="hub-todo-status"
                disabled={controlsLocked}
                value={statusFilter}
                options={[
                  { value: "all", label: "全部状态" },
                  { value: "incomplete", label: "未完成" },
                  { value: "completed", label: "已完成" },
                  { value: "skipped", label: "已跳过的重复待办" },
                ]}
                onValueChange={(value) =>
                  onFilterChange({
                    status: value as TodoStatusFilter,
                    due: dueFilter,
                    plan: planFilter,
                    recurring: includeRecurring,
                  })
                }
              />
            </div>

            <div className="space-y-1">
              <label
                htmlFor="hub-todo-recurring"
                className="text-xs font-medium text-ink-secondary"
              >
                重复发生项
              </label>
              <Select
                id="hub-todo-recurring"
                disabled={controlsLocked}
                value={includeRecurring}
                options={[
                  { value: "true", label: "含当前日历范围的未生成项" },
                  { value: "false", label: "只看已经建立的任务" },
                ]}
                onValueChange={(value) =>
                  onFilterChange({
                    status: statusFilter,
                    due: dueFilter,
                    plan: planFilter,
                    recurring: value as "true" | "false",
                  })
                }
              />
            </div>

            <div className="space-y-1">
              <label
                htmlFor="hub-todo-due"
                className="text-xs font-medium text-ink-secondary"
              >
                截止分类
              </label>
              <Select
                id="hub-todo-due"
                disabled={controlsLocked}
                value={dueFilter}
                options={[
                  { value: "all", label: "全部截止状态" },
                  { value: "today", label: "今日到期（含今日已逾期）" },
                  { value: "overdue", label: "逾期（仅未完成）" },
                  { value: "future", label: "未来到期（今天之后）" },
                  { value: "none", label: "无截止信息" },
                ]}
                onValueChange={(value) =>
                  onFilterChange({
                    status: statusFilter,
                    due: value as TodoDueFilter,
                    plan: planFilter,
                    recurring: includeRecurring,
                  })
                }
              />
            </div>

            <div className="space-y-1">
              <label
                htmlFor="hub-todo-plan"
                className="text-xs font-medium text-ink-secondary"
              >
                计划安排
              </label>
              <Select
                id="hub-todo-plan"
                disabled={controlsLocked}
                value={planFilter}
                options={[
                  { value: "all", label: "全部计划状态" },
                  { value: "today", label: "今日计划（含已结束）" },
                  { value: "none", label: "未安排" },
                ]}
                onValueChange={(value) =>
                  onFilterChange({
                    status: statusFilter,
                    due: dueFilter,
                    plan: value as TodoPlanFilter,
                    recurring: includeRecurring,
                  })
                }
              />
            </div>
          </div>
        ) : null}

        <details className="mt-3 text-[11px] text-ink-muted">
          <summary className="cursor-pointer hover:text-ink-secondary">
            计划、截止与重复任务的范围说明
          </summary>
          <p className="mt-1.5 leading-relaxed">
            完成按钮直接基于当前所见版本提交（不做乐观更新）。视图与筛选会在本浏览器保留，重新打开从今天开始。截止日期包含当天，以工作台时区判断今天；具体时间到点即逾期。重复规则的未生成项只展开当前日历日期范围。已跳过项不计入未完成，也不触发提醒。
          </p>
        </details>
      </Card>

      <Card className="overflow-hidden">
        {todos.length === 0 && occurrences.length === 0 ? (
          <div className="p-4">
            <EmptyState
              title={loaded ? "此筛选下没有待办" : "登录后查看待办"}
              description={
                loaded
                  ? "调整完成状态、截止分类或计划安排筛选后再试。"
                  : "连接会话后加载待办清单与服务器分类依据。"
              }
            />
          </div>
        ) : (
          <ul className="divide-y divide-line-subtle/80">
            {todos.map((todo) => {
              const associations =
                todo.relations?.project_ids.filter(
                  (id) => id !== todo.relations?.primary_project_id,
                ) ?? [];
              return (
                <li
                  key={todo.id}
                  className={cn(
                    "flex flex-col gap-2 px-4 py-3 transition-colors hover:bg-surface-hover/60 sm:flex-row sm:items-center sm:justify-between",
                    todo.completed && "opacity-75",
                  )}
                >
                  <button
                    type="button"
                    onClick={() => onOpenTodo(todo.id)}
                    className="min-w-0 flex-1 cursor-pointer text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      <span
                        className={cn(
                          "text-[13px] font-medium text-ink break-words",
                          todo.completed && "line-through text-ink-secondary",
                        )}
                      >
                        {statusText(todo)} · {todo.title}
                      </span>
                      {todo.source ? (
                        <Badge variant="accent">重复实例</Badge>
                      ) : null}
                      {todo.skipped ? (
                        <Badge variant="warning">已跳过</Badge>
                      ) : null}
                    </div>
                    <p className="mt-1 text-xs text-ink-muted tabular-nums break-words">
                      {planSummary(todo)} · {deadlineSummary(todo)}
                      {completionSummary(todo)}
                      {todo.source ? ` · ↻ 重复 / ${todo.source.nominal_date}` : ""}
                      {todo.relations?.parent_id
                        ? ` · 子任务 / ${taskTitle(todo.relations.parent_id)}`
                        : ""}
                      {todo.relations?.primary_project_id
                        ? ` · 主要归属 / ${projectTitle(todo.relations.primary_project_id)}`
                        : ""}
                    </p>
                    {associations.length > 0 ? (
                      <p className="mt-0.5 text-[11px] text-ink-muted break-words">
                        关联 / {associations.map(projectTitle).join("、")}
                      </p>
                    ) : null}
                  </button>

                  {!todo.skipped ? (
                    <div className="flex shrink-0 items-center">
                      <Button
                        variant={todo.completed ? "secondary" : "outline"}
                        size="sm"
                        disabled={quickBlocked}
                        aria-label={`${todo.completed ? "取消完成" : "完成"}：${todo.title}`}
                        title="联网后直接保存；计划、截止与子任务保持独立"
                        onClick={() => onQuickToggleTodo(todo)}
                      >
                        {todo.completed ? (
                          <>
                            <RotateCcw />
                            <span>取消完成</span>
                          </>
                        ) : (
                          <>
                            <Check />
                            <span>完成</span>
                          </>
                        )}
                      </Button>
                    </div>
                  ) : null}
                </li>
              );
            })}

            {occurrences.map((item) => (
              <li
                key={`occ:${item.todo_id}`}
                className="flex flex-col gap-2 bg-accent-soft/15 px-4 py-3 transition-colors hover:bg-accent-soft/30 sm:flex-row sm:items-center sm:justify-between"
              >
                <button
                  type="button"
                  onClick={() => onOpenOccurrence(item)}
                  className="min-w-0 flex-1 cursor-pointer text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-[13px] font-medium text-ink break-words">
                      ↻ 未生成 · {item.title}
                    </span>
                    <Badge variant="secondary">待办系列</Badge>
                  </div>
                  <p className="mt-1 text-xs text-ink-muted tabular-nums">
                    发生日期 {item.nominal_date} · 打开后可建立、完成或跳过这一次
                  </p>
                </button>
                <div className="flex shrink-0 items-center">
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={quickBlocked}
                    aria-label={`完成这一次：${item.title} · ${item.nominal_date}`}
                    onClick={() => onQuickCompleteOccurrence(item)}
                  >
                    <Check />
                    <span>完成这一次</span>
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </Card>
    </div>
  );
}
