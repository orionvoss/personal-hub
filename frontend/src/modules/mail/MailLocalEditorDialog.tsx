import { useId, useState, type FormEvent } from "react";
import { ReferencePicker } from "@/components/references/ReferencePicker";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import type { WorkspaceIO } from "@/core/types";
import type { MailLink, MailLocal, MailMessageSnapshot } from "./types";
import { diagnoseMailLocal, parseMailTagsInput } from "./validation";

export function MailLocalEditorDialog({
  open,
  snapshot,
  io,
  available,
  offline,
  conflictSnapshot,
  onClose,
  onSave,
}: {
  open: boolean;
  snapshot: MailMessageSnapshot | null;
  io: WorkspaceIO;
  available: boolean;
  offline: boolean;
  conflictSnapshot: MailMessageSnapshot | null;
  onClose: () => void;
  onSave: (snapshot: MailMessageSnapshot, local: MailLocal) => void;
}) {
  const titleId = useId();
  const [tagsText, setTagsText] = useState(
    () => snapshot?.data?.local.tags.join(", ") ?? "",
  );
  const [archived, setArchived] = useState(
    () => snapshot?.data?.local.archived ?? false,
  );
  const [links, setLinks] = useState<MailLink[]>(
    () => snapshot?.data?.local.links.map((item) => ({ ...item })) ?? [],
  );
  const [error, setError] = useState("");

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!snapshot?.data || !available) return;
    if (offline) {
      setError("请联网后保存。");
      return;
    }
    const local: MailLocal = {
      read: snapshot.data.local.read,
      tags: parseMailTagsInput(tagsText),
      archived,
      links,
    };
    const problem = diagnoseMailLocal(local);
    if (problem) {
      setError(problem);
      return;
    }
    setError("");
    onSave(snapshot, local);
  };

  return (
    <Dialog
      open={open && Boolean(snapshot)}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title="整理邮件"
      description={
        snapshot
          ? `原版本 ${snapshot.version}；只更新 Hub 本地整理，不改动原邮箱。`
          : undefined
      }
      titleId={titleId}
      className="w-[min(620px,calc(100vw-24px))]"
      footer={
        <>
          <Button variant="secondary" onClick={onClose}>
            取消
          </Button>
          <Button
            type="submit"
            form="mail-local-editor-form"
            variant="primary"
            disabled={!available || offline}
          >
            保存整理
          </Button>
        </>
      }
    >
      <form
        id="mail-local-editor-form"
        onSubmit={handleSubmit}
        className="space-y-4"
      >
        {conflictSnapshot ? (
          <p
            role="alert"
            className="rounded-lg border border-warning/35 bg-warning-soft/60 px-3 py-2 text-xs text-warning"
          >
            服务器上的邮件已更新至版本 {conflictSnapshot.version}
            ，请关闭后重新核对再保存。
          </p>
        ) : null}

        <div className="space-y-1.5">
          <label
            htmlFor="mail-local-tags"
            className="block text-xs font-medium text-ink"
          >
            标签（逗号分隔，最多 32 个去重，每项不超过 64 字节）
          </label>
          <Input
            id="mail-local-tags"
            value={tagsText}
            disabled={!available}
            placeholder="例如：待回复, 发票, 项目评审"
            onChange={(e) => {
              setTagsText(e.target.value);
              setError("");
            }}
          />
        </div>

        <div className="flex items-center justify-between gap-3 rounded-xl border border-line-subtle bg-input/50 px-3.5 py-2.5">
          <div>
            <p className="text-xs font-medium text-ink">在 Hub 归档</p>
            <p className="text-[11px] text-ink-muted">
              仅影响 Hub 筛选展示，不移动原邮箱邮件。
            </p>
          </div>
          <Switch
            aria-label="在 Hub 归档"
            checked={archived}
            disabled={!available}
            onCheckedChange={setArchived}
          />
        </div>

        <ReferencePicker
          io={io}
          links={links}
          disabled={!available}
          offline={offline}
          onChange={(next) => {
            setLinks(next);
            setError("");
          }}
          saveHint="已加入关联列表，保存整理后生效。"
        />

        {error ? (
          <p role="alert" className="text-xs text-danger">
            {error}
          </p>
        ) : null}
      </form>
    </Dialog>
  );
}
