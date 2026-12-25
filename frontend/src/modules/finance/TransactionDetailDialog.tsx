import { CopyPlus, Pencil, Scale } from "lucide-react";
import { useId } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { formatExactAmount } from "./money";
import type {
  FinanceEndpointInfo,
  FinanceTransactionSnapshot,
} from "./types";
import { FINANCE_KIND_LABELS } from "./validation";

export function TransactionDetailDialog({
  snapshot,
  endpoints,
  writeLocked,
  offline,
  onClose,
  onEdit,
  onReuse,
}: {
  snapshot: FinanceTransactionSnapshot | null;
  endpoints: FinanceEndpointInfo[];
  writeLocked: boolean;
  offline: boolean;
  onClose: () => void;
  onEdit: (snapshot: FinanceTransactionSnapshot) => void;
  onReuse: (snapshot: FinanceTransactionSnapshot) => void;
}) {
  const titleId = useId();
  const data = snapshot?.data;
  const endpointText = (id: string) => {
    const found = endpoints.find((e) => e.id === id);
    return found ? `${found.account.data?.name ?? ""} / ${found.currency}` : id;
  };
  const isAdjustment = data?.kind === "adjustment";

  return (
    <Dialog
      open={Boolean(snapshot && data)}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={snapshot ? `账单详情 · 版本 ${snapshot.version}` : "账单详情"}
      description={snapshot ? `对象 ID：${snapshot.id}` : undefined}
      titleId={titleId}
      className="w-[min(520px,calc(100vw-24px))]"
      footer={
        snapshot && data ? (
          <>
            {!isAdjustment ? (
              <Button
                variant="outline"
                size="sm"
                disabled={writeLocked || offline}
                onClick={() => onReuse(snapshot)}
              >
                <CopyPlus />
                <span>再记一笔</span>
              </Button>
            ) : null}
            <Button
              variant="primary"
              size="sm"
              disabled={writeLocked || offline}
              onClick={() => onEdit(snapshot)}
            >
              {isAdjustment ? <Scale /> : <Pencil />}
              <span>{isAdjustment ? "专用余额调整" : "编辑"}</span>
            </Button>
            <Button variant="secondary" size="sm" onClick={onClose}>
              关闭
            </Button>
          </>
        ) : null
      }
    >
      {data ? (
        <dl className="space-y-3 text-[13px]">
          <div className="flex flex-wrap items-center gap-2">
            <Badge variant={isAdjustment ? "warning" : "accent"}>
              {FINANCE_KIND_LABELS[data.kind]}
            </Badge>
            <span className="text-ink-secondary tabular-nums">
              {data.date} {data.minute}
            </span>
          </div>

          {data.from ? (
            <div className="rounded-lg border border-line-subtle bg-input/60 px-3.5 py-2.5">
              <dt className="text-xs text-ink-muted">付款</dt>
              <dd className="mt-1 flex flex-wrap items-baseline justify-between gap-2 tabular-nums">
                <span className="text-ink">{endpointText(data.from.endpoint)}</span>
                <span className="font-semibold text-danger">
                  −{formatExactAmount(data.from.amount)}
                </span>
              </dd>
            </div>
          ) : null}

          {data.to ? (
            <div className="rounded-lg border border-line-subtle bg-input/60 px-3.5 py-2.5">
              <dt className="text-xs text-ink-muted">收款</dt>
              <dd className="mt-1 flex flex-wrap items-baseline justify-between gap-2 tabular-nums">
                <span className="text-ink">{endpointText(data.to.endpoint)}</span>
                <span className="font-semibold text-success">
                  +{formatExactAmount(data.to.amount)}
                </span>
              </dd>
            </div>
          ) : null}

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <dt className="text-xs text-ink-muted">分类</dt>
              <dd className="mt-0.5 text-ink">{data.category || "未分类"}</dd>
            </div>
            {data.kind === "expense" ? (
              <div>
                <dt className="text-xs text-ink-muted">计入预算</dt>
                <dd className="mt-0.5 text-ink">
                  {data.included_in_budget ? "是" : "否"}
                </dd>
              </div>
            ) : null}
          </div>

          <div>
            <dt className="text-xs text-ink-muted">备注</dt>
            <dd className="mt-0.5 whitespace-pre-wrap break-words text-ink-secondary">
              {data.note || "无"}
            </dd>
          </div>

          {isAdjustment ? (
            <p className="rounded-lg border border-warning/30 bg-warning-soft/70 px-3 py-2 text-xs text-warning">
              余额调整不计入收入、支出与预算，且不能用于「再记一笔」。
            </p>
          ) : null}
        </dl>
      ) : null}
    </Dialog>
  );
}
