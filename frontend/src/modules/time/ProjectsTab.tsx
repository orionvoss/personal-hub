import {
  ArrowLeft,
  Check,
  Edit3,
  FolderPlus,
  Plus,
  RotateCcw,
} from "lucide-react";
import { useRef } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import type { Todo } from "@/core/types";
import { cn } from "@/lib/utils";
import type { ProjectData, ProjectSnapshot } from "./types";

type ActiveProject = ProjectSnapshot & { data: ProjectData };

const DEPTH_CLASSES = [
  "hub-project-depth-0",
  "hub-project-depth-1",
  "hub-project-depth-2",
  "hub-project-depth-3",
  "hub-project-depth-4",
  "hub-project-depth-5",
] as const;

export interface ProjectsTabProps {
  projects: ActiveProject[];
  tasks: Todo[];
  selectedId: string | null;
  hasSession: boolean;
  controlsLocked: boolean;
  writeLocked: boolean;
  offline: boolean;
  hasReturnToTask: boolean;
  onSelect: (id: string) => void;
  onNewProject: (parentId: string | null) => void;
  onEditProject: (project: ActiveProject) => void;
  onNewTaskInProject: (projectId: string) => void;
  onOpenTodo: (id: string) => void;
  onQuickToggleTodo: (todo: Todo) => void;
  onReturnToTask: () => void;
}

export function ProjectsTab({
  projects,
  tasks,
  selectedId,
  hasSession,
  controlsLocked,
  writeLocked,
  offline,
  hasReturnToTask,
  onSelect,
  onNewProject,
  onEditProject,
  onNewTaskInProject,
  onOpenTodo,
  onQuickToggleTodo,
  onReturnToTask,
}: ProjectsTabProps) {
  const listRef = useRef<HTMLDivElement>(null);
  const titleById = new Map(projects.map((p) => [p.id, p.data.title]));
  const projectTitle = (id: string) => titleById.get(id) ?? id;

  // Build DFS tree order without recursion limits or inline style indentation.
  const childrenMap = new Map<string, ActiveProject[]>();
  for (const p of projects) {
    const parent = p.data.parent_id ?? "";
    const list = childrenMap.get(parent) ?? [];
    list.push(p);
    childrenMap.set(parent, list);
  }
  const treeRows: { project: ActiveProject; depth: number }[] = [];
  const stack: [ActiveProject, number][] = (childrenMap.get("") ?? [])
    .slice()
    .reverse()
    .map((p) => [p, 0]);
  while (stack.length > 0) {
    const [project, depth] = stack.pop()!;
    treeRows.push({ project, depth });
    const children = childrenMap.get(project.id) ?? [];
    for (let i = children.length - 1; i >= 0; i--) {
      const child = children[i];
      if (child) stack.push([child, depth + 1]);
    }
  }

  const selectedProject =
    projects.find((p) => p.id === selectedId) ?? null;

  const linkedTasks = selectedProject
    ? tasks.filter(
        (t) =>
          !t.deleted &&
          (t.relations?.primary_project_id === selectedProject.id ||
            t.relations?.project_ids.includes(selectedProject.id)),
      )
    : [];

  const quickBlocked = writeLocked || offline;

  return (
    <div className="space-y-4">
      <Card className="p-3 sm:p-4">
        <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
          <div>
            <h2 className="text-base font-semibold tracking-tight text-ink">
              项目／时期
            </h2>
            <p className="mt-0.5 text-xs text-ink-muted">
              用层次整理工作。日期可以留空，不会改变任务的计划或截止；这里展示直接归属与关联的同一份任务。
            </p>
          </div>
          <Button
            variant="primary"
            size="sm"
            disabled={quickBlocked}
            onClick={() => onNewProject(null)}
            className="shrink-0"
          >
            <Plus />
            <span>新建项目／时期</span>
          </Button>
        </div>
      </Card>

      <div className="grid grid-cols-1 items-start gap-4 md:grid-cols-[minmax(220px,300px)_minmax(0,1fr)]">
        <Card className="overflow-hidden p-2">
          <div
            ref={listRef}
            aria-label="项目与时期层次"
            className="max-h-[260px] space-y-1 overflow-y-auto md:max-h-[520px]"
          >
            {treeRows.length === 0 ? (
              <p className="py-6 text-center text-xs text-ink-muted">
                {hasSession ? "还没有项目／时期。" : "登录后查看项目／时期。"}
              </p>
            ) : (
              treeRows.map(({ project, depth }) => {
                const depthClass = DEPTH_CLASSES[Math.min(depth, 5)];
                const isSelected = project.id === selectedId;
                return (
                  <button
                    key={project.id}
                    type="button"
                    aria-pressed={isSelected}
                    aria-label={`${project.data.title}，第 ${depth + 1} 层${
                      project.data.parent_id
                        ? `，父级 ${projectTitle(project.data.parent_id)}`
                        : ""
                    }`}
                    onClick={() => onSelect(project.id)}
                    className={cn(
                      "block w-full cursor-pointer rounded-lg border py-2 pr-3 text-left text-[13px] transition-colors break-words",
                      "focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring",
                      depthClass,
                      isSelected
                        ? "border-accent/55 bg-accent-soft text-[#d4daff]"
                        : "border-transparent text-ink-secondary hover:bg-surface-hover hover:text-ink",
                    )}
                  >
                    {depth > 0 ? "↳ " : ""}
                    {project.data.kind === "period" ? "时期 · " : "项目 · "}
                    {project.data.title}
                  </button>
                );
              })
            )}
          </div>
        </Card>

        <Card aria-live="polite" className="min-w-0 p-4 sm:p-5">
          {!selectedProject ? (
            <EmptyState
              title="选择一个项目或时期"
              description="从左侧层次列表中选择节点，查看起止日期、父级以及直接归属或关联的任务。"
            />
          ) : (
            <div className="space-y-4">
              <div className="flex flex-wrap items-center gap-2">
                {hasReturnToTask ? (
                  <Button
                    variant="subtle"
                    size="sm"
                    onClick={onReturnToTask}
                  >
                    <ArrowLeft />
                    <span>返回任务</span>
                  </Button>
                ) : null}
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    const current = listRef.current?.querySelector<HTMLButtonElement>(
                      '[aria-pressed="true"]',
                    );
                    current?.focus();
                    current?.scrollIntoView({ block: "nearest" });
                  }}
                  className="md:hidden"
                >
                  <ArrowLeft />
                  <span>返回项目／时期列表</span>
                </Button>
              </div>

              <div className="space-y-1.5 border-b border-line-subtle pb-4">
                <div className="flex flex-wrap items-center gap-2">
                  <h3 className="text-lg font-semibold tracking-tight text-ink break-words">
                    {selectedProject.data.title}
                  </h3>
                  <Badge variant="accent">
                    {selectedProject.data.kind === "period" ? "时期" : "项目"}
                  </Badge>
                </div>
                <p className="text-xs text-ink-muted tabular-nums">
                  {selectedProject.data.start_date ?? "未设开始"} —{" "}
                  {selectedProject.data.end_date ?? "未设结束"}
                </p>
                {selectedProject.data.parent_id ? (
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={controlsLocked}
                    onClick={() => onSelect(selectedProject.data.parent_id!)}
                    className="-ml-2 h-7 px-2 text-xs text-accent"
                  >
                    父级：{projectTitle(selectedProject.data.parent_id)}
                  </Button>
                ) : null}
                {selectedProject.data.description ? (
                  <p className="pt-1 text-[13px] leading-relaxed whitespace-pre-wrap text-ink-secondary break-words">
                    {selectedProject.data.description}
                  </p>
                ) : null}

                <div className="flex flex-wrap gap-2 pt-2">
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={quickBlocked}
                    onClick={() => onEditProject(selectedProject)}
                  >
                    <Edit3 />
                    <span>编辑／移动</span>
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={quickBlocked}
                    onClick={() => onNewProject(selectedProject.id)}
                  >
                    <FolderPlus />
                    <span>新建下级</span>
                  </Button>
                  <Button
                    variant="primary"
                    size="sm"
                    disabled={quickBlocked}
                    onClick={() => onNewTaskInProject(selectedProject.id)}
                  >
                    <Plus />
                    <span>在此新建任务</span>
                  </Button>
                </div>
              </div>

              <div className="space-y-2.5">
                <h4 className="text-xs font-semibold tracking-wider text-ink-secondary">
                  直接归属与关联 · {linkedTasks.length} 项
                </h4>

                {linkedTasks.length === 0 ? (
                  <p className="rounded-xl border border-dashed border-line-subtle bg-input/40 px-4 py-6 text-center text-xs text-ink-muted">
                    暂无直接归属或关联的任务。
                  </p>
                ) : (
                  <ul className="divide-y divide-line-subtle/80 overflow-hidden rounded-xl border border-line-subtle bg-input/40">
                    {linkedTasks.map((t) => {
                      const isPrimary =
                        t.relations?.primary_project_id === selectedProject.id;
                      return (
                        <li
                          key={t.id}
                          className="flex flex-col gap-2 px-3.5 py-2.5 transition-colors hover:bg-surface-hover/60 sm:flex-row sm:items-center sm:justify-between"
                        >
                          <button
                            type="button"
                            onClick={() => onOpenTodo(t.id)}
                            className="flex min-w-0 flex-1 cursor-pointer flex-wrap items-center gap-2 text-left text-[13px] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                          >
                            <span
                              className={cn(
                                "font-medium text-ink break-words",
                                t.completed && "text-ink-secondary line-through",
                              )}
                            >
                              {t.source ? "↻ " : ""}
                              {t.skipped
                                ? "↷ 已跳过 · "
                                : t.completed
                                  ? "☑ "
                                  : "☐ "}
                              {t.title}
                            </span>
                            <Badge variant={isPrimary ? "accent" : "secondary"}>
                              {isPrimary ? "主要归属" : "关联"}
                            </Badge>
                          </button>

                          {!t.skipped ? (
                            <Button
                              variant={t.completed ? "secondary" : "outline"}
                              size="sm"
                              disabled={quickBlocked}
                              aria-label={`${t.completed ? "取消完成" : "完成"}：${t.title}`}
                              onClick={() => onQuickToggleTodo(t)}
                              className="shrink-0"
                            >
                              {t.completed ? (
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
                          ) : null}
                        </li>
                      );
                    })}
                  </ul>
                )}
              </div>
            </div>
          )}
        </Card>
      </div>
    </div>
  );
}
