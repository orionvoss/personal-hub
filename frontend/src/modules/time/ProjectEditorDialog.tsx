import { AlertTriangle, RotateCw, Trash2 } from "lucide-react";
import { useId, useState, type FormEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { ProjectData, ProjectKind, ProjectSnapshot } from "./types";

type ActiveProject = ProjectSnapshot & { data: ProjectData };

export interface ProjectEditorDialogProps {
  open: boolean;
  editing: ActiveProject | null;
  defaultParentId: string | null;
  projects: ActiveProject[];
  busy: boolean;
  isPendingWrite: boolean;
  offline: boolean;
  conflictVisible: boolean;
  externalError: string | null;
  onClose: () => void;
  onCommit: (
    path: string,
    method: "POST" | "PUT" | "DELETE",
    body: Record<string, unknown>,
  ) => void;
  onRetryPending: () => void;
  onReload: (id: string) => void;
}

export function ProjectEditorDialog({
  open,
  editing,
  defaultParentId,
  projects,
  busy,
  isPendingWrite,
  offline,
  conflictVisible,
  externalError,
  onClose,
  onCommit,
  onRetryPending,
  onReload,
}: ProjectEditorDialogProps) {
  const titleId = useId();
  const [createId] = useState(() => `p-${crypto.randomUUID()}`);
  const [title, setTitle] = useState(editing?.data.title ?? "");
  const [kind, setKind] = useState<ProjectKind>(editing?.data.kind ?? "project");
  const [parentId, setParentId] = useState(
    editing?.data.parent_id ?? defaultParentId ?? "",
  );
  const [startDate, setStartDate] = useState(editing?.data.start_date ?? "");
  const [endDate, setEndDate] = useState(editing?.data.end_date ?? "");
  const [description, setDescription] = useState(
    editing?.data.description ?? "",
  );
  const [deleteOpen, setDeleteOpen] = useState(false);

  const locked = busy || isPendingWrite;
  const titleById = new Map(projects.map((p) => [p.id, p.data.title]));

  const parentOptions = [
    { value: "", label: "无" },
    ...projects
      .filter((p) => p.id !== editing?.id)
      .map((p) => ({
        value: p.id,
        label: `${p.data.title} · ${p.data.kind === "period" ? "时期" : "项目"}${
          p.data.parent_id
            ? ` / ${titleById.get(p.data.parent_id) ?? p.data.parent_id}`
            : ""
        }`,
      })),
    ...(parentId && !projects.some((p) => p.id === parentId)
      ? [{ value: parentId, label: parentId }]
      : []),
  ];

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (locked || offline) return;
    const data = {
      kind,
      title,
      description: description || null,
      start_date: startDate || null,
      end_date: endDate || null,
      parent_id: parentId || null,
    };
    const body: Record<string, unknown> = {
      request_id: crypto.randomUUID(),
      base_version: editing?.version ?? 0,
      data,
    };
    if (!editing) body.id = createId;
    onCommit(
      editing ? `/projects/${editing.id}` : "/projects",
      editing ? "PUT" : "POST",
      body,
    );
  };

  const handleConfirmDelete = () => {
    if (!editing || locked || offline) return;
    setDeleteOpen(false);
    onCommit(`/projects/${editing.id}`, "DELETE", {
      request_id: crypto.randomUUID(),
      base_version: editing.version,
    });
  };

  return (
    <>
      <Dialog
        open={open}
        onOpenChange={(next) => {
          if (!next) onClose();
        }}
        title={editing ? "项目／时期详情与编辑" : "新建项目／时期"}
        titleId={titleId}
        className="w-[min(520px,calc(100vw-24px))]"
        footer={
          <div className="flex w-full flex-wrap items-center gap-2">
            {editing ? (
              <Button
                variant="destructive"
                size="sm"
                disabled={locked || offline}
                onClick={() => setDeleteOpen(true)}
              >
                <Trash2 />
                <span>删除项目／时期</span>
              </Button>
            ) : null}
            <span className="flex-1" />
            <Button variant="secondary" size="sm" onClick={onClose}>
              取消
            </Button>
            <Button
              type="submit"
              form="hub-project-form"
              variant="primary"
              size="sm"
              disabled={locked || offline}
            >
              保存
            </Button>
          </div>
        }
      >
        <form
          id="hub-project-form"
          onSubmit={handleSubmit}
          className="space-y-4"
        >
          {editing ? (
            <details className="rounded-lg border border-line-subtle bg-input/40 px-3 py-2 text-xs">
              <summary className="cursor-pointer font-medium text-ink-secondary">
                版本与同步信息
              </summary>
              <p className="mt-1 text-ink-muted tabular-nums">
                服务器版本 {editing.version}
              </p>
            </details>
          ) : null}

          <div className="space-y-1">
            <label
              htmlFor="hub-project-title"
              className="text-xs font-medium text-ink-secondary"
            >
              名称
            </label>
            <Input
              id="hub-project-title"
              autoFocus
              required
              autoComplete="off"
              disabled={locked}
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1">
              <label className="text-xs font-medium text-ink-secondary">
                类型
              </label>
              <Select
                aria-label="类型"
                disabled={locked}
                value={kind}
                options={[
                  { value: "project", label: "项目" },
                  { value: "period", label: "时期" },
                ]}
                onValueChange={(value) => setKind(value as ProjectKind)}
              />
            </div>
            <div className="space-y-1">
              <label className="text-xs font-medium text-ink-secondary">
                父级
              </label>
              <Select
                aria-label="父级"
                disabled={locked}
                value={parentId}
                options={parentOptions}
                onValueChange={setParentId}
              />
            </div>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1">
              <label
                htmlFor="hub-project-start"
                className="text-xs font-medium text-ink-secondary"
              >
                开始日期（可选）
              </label>
              <input
                id="hub-project-start"
                type="date"
                min="1900-01-01"
                max="9998-12-31"
                disabled={locked}
                value={startDate}
                onChange={(e) => setStartDate(e.target.value)}
                className="h-9 w-full rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
              />
            </div>
            <div className="space-y-1">
              <label
                htmlFor="hub-project-end"
                className="text-xs font-medium text-ink-secondary"
              >
                结束日期（可选，包含当天）
              </label>
              <input
                id="hub-project-end"
                type="date"
                min={startDate || "1900-01-01"}
                max="9998-12-31"
                disabled={locked}
                value={endDate}
                onChange={(e) => setEndDate(e.target.value)}
                className="h-9 w-full rounded-lg border border-line bg-input px-2.5 text-xs text-ink tabular-nums disabled:opacity-45"
              />
            </div>
          </div>

          <p className="text-[11px] leading-relaxed text-ink-muted">
            可无日期、只填一端或填写两端；起止可为同一天。日期不约束子级或任务。移动到顶层请选择“无”。
          </p>

          <div className="space-y-1">
            <label
              htmlFor="hub-project-description"
              className="text-xs font-medium text-ink-secondary"
            >
              描述（可选）
            </label>
            <textarea
              id="hub-project-description"
              rows={3}
              disabled={locked}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              className="w-full rounded-lg border border-line bg-input px-3 py-2 text-[13px] text-ink placeholder:text-ink-muted transition-colors hover:border-line-strong focus-visible:border-accent focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-ring/45 disabled:opacity-45"
            />
          </div>

          <p className="text-[11px] leading-relaxed text-ink-muted">
            删除前须先移动子级，并在任务中解除主要归属和关联。不会连带删除任务。
          </p>

          {externalError ? (
            <div
              role="alert"
              className="flex items-start gap-2 rounded-lg border border-danger/35 bg-danger-soft px-3 py-2 text-xs text-[#f8c4cd]"
            >
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <span>{externalError}</span>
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
              <span>重试原请求</span>
            </Button>
          ) : null}

          {conflictVisible && editing ? (
            <Button
              variant="outline"
              size="sm"
              disabled={locked || offline}
              onClick={() => onReload(editing.id)}
            >
              载入最新项目
            </Button>
          ) : null}
        </form>
      </Dialog>

      <AlertDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title="永久删除项目／时期？"
        description="删除前须先移动子级，并在任务中解除主要归属和关联。不会连带删除任务。"
        confirmLabel="确认永久删除"
        destructive
        busy={busy}
        onConfirm={handleConfirmDelete}
      />
    </>
  );
}
