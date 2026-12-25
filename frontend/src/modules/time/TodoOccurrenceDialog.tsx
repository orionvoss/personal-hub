import { RotateCw } from "lucide-react";
import { useId } from "react";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { StatusBanner } from "@/components/ui/toast";
import type { TodoOccurrence } from "@/core/types";

export interface TodoOccurrenceDialogProps {
  occurrence: TodoOccurrence | null;
  busy: boolean;
  isPendingWrite: boolean;
  offline: boolean;
  externalError: string | null;
  onClose: () => void;
  onMaterialize: (
    item: TodoOccurrence,
    action: "open" | "complete" | "skip",
  ) => void;
  onOpenSeries: (seriesId: string) => void;
  onRetryPending: () => void;
}

export function TodoOccurrenceDialog({
  occurrence,
  busy,
  isPendingWrite,
  offline,
  externalError,
  onClose,
  onMaterialize,
  onOpenSeries,
  onRetryPending,
}: TodoOccurrenceDialogProps) {
  const titleId = useId();
  const locked = busy || isPendingWrite || offline;

  return (
    <Dialog
      open={Boolean(occurrence)}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title="重复待办发生项"
      titleId={titleId}
      className="w-[min(480px,calc(100vw-24px))]"
      footer={
        occurrence ? (
          <div className="flex w-full flex-wrap items-center gap-2">
            <Button
              variant="ghost"
              size="sm"
              disabled={busy}
              onClick={() => onOpenSeries(occurrence.series_id)}
              className="text-accent"
            >
              查看系列规则
            </Button>
            <span className="flex-1" />
            <Button variant="secondary" size="sm" onClick={onClose}>
              关闭
            </Button>
          </div>
        ) : undefined
      }
    >
      {occurrence ? (
        <div className="space-y-4">
          <div className="space-y-1">
            <h3 className="text-base font-semibold text-ink break-words">
              {occurrence.title}
            </h3>
            <p className="text-xs text-ink-muted tabular-nums">
              发生日期 {occurrence.nominal_date} · 系列版本{" "}
              {occurrence.series_version}
            </p>
          </div>

          <p className="text-xs leading-relaxed text-ink-secondary">
            这一次尚未建立任务。下方操作只处理当前发生日期；之后可独立修改标题、时段、截止和归属，不会改变其他次。
          </p>

          <div className="flex flex-col gap-2 sm:flex-row sm:flex-wrap">
            <Button
              variant="primary"
              size="sm"
              disabled={locked}
              onClick={() => onMaterialize(occurrence, "open")}
            >
              建立本次任务并编辑
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={locked}
              onClick={() => onMaterialize(occurrence, "complete")}
            >
              完成这一次（现在）
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={locked}
              onClick={() => onMaterialize(occurrence, "skip")}
            >
              跳过这一次
            </Button>
          </div>

          {externalError ? (
            <StatusBanner tone="error" className="px-3 py-2 text-xs">
              {externalError}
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
      ) : null}
    </Dialog>
  );
}
