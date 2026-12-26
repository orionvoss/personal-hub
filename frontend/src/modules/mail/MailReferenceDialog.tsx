import { AlertTriangle } from "lucide-react";
import { useId } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { formatMailTimestamp } from "./order";
import type { MailSnapshot } from "./types";
import {
  MAIL_ACCOUNT_DETAIL_STATES,
  MAIL_PROVIDER_NAMES,
  mailErrorMessage,
} from "./validation";

export function MailReferenceDialog({
  open,
  snapshot,
  error,
  loading,
  displayZone,
  accountLabel,
  onClose,
}: {
  open: boolean;
  snapshot: MailSnapshot | null;
  error: string | null;
  loading: boolean;
  displayZone: string;
  accountLabel: (id: string) => string;
  onClose: () => void;
}) {
  const titleId = useId();
  const title =
    snapshot?.kind === "account"
      ? "来源邮箱"
      : snapshot?.kind === "folder"
        ? "邮件文件夹"
        : "邮件关联详情";

  const folderMissing =
    snapshot?.kind === "folder" && Boolean(snapshot.data?.remote_missing);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={title}
      description={
        snapshot
          ? `只读查看 · 版本 ${snapshot.version} · ${snapshot.id}`
          : "只读查看"
      }
      titleId={titleId}
      className="w-[min(520px,calc(100vw-24px))]"
      footer={
        <Button variant="secondary" size="sm" onClick={onClose}>
          关闭
        </Button>
      }
    >
      <div className="space-y-4">
        {loading ? (
          <p className="py-6 text-center text-xs text-ink-muted">
            正在读取关联对象…
          </p>
        ) : error ? (
          <p role="alert" className="py-4 text-xs text-danger">
            {error}
          </p>
        ) : snapshot?.kind === "account" && snapshot.data ? (
          <div className="space-y-3">
            <div className="rounded-xl border border-line-subtle bg-input/50 p-4 text-xs">
              <p className="text-sm font-semibold text-ink">
                {snapshot.data.label}
              </p>
              <p className="mt-1 text-ink-secondary">
                {snapshot.data.address || "尚未绑定邮箱地址"}
              </p>
              <dl className="mt-3 grid grid-cols-[76px_minmax(0,1fr)] gap-x-2 gap-y-1.5 text-ink-secondary">
                <dt className="text-ink-muted">来源服务</dt>
                <dd>{MAIL_PROVIDER_NAMES[snapshot.data.provider]}</dd>
                <dt className="text-ink-muted">连接状态</dt>
                <dd>
                  <Badge
                    variant={
                      snapshot.data.status === "ready"
                        ? "success"
                        : snapshot.data.status === "error" ||
                            snapshot.data.status === "expired"
                          ? "destructive"
                          : "secondary"
                    }
                  >
                    {MAIL_ACCOUNT_DETAIL_STATES[snapshot.data.status] ??
                      snapshot.data.status}
                  </Badge>
                </dd>
                <dt className="text-ink-muted">启用状态</dt>
                <dd>{snapshot.data.enabled ? "已启用" : "已停用"}</dd>
                <dt className="text-ink-muted">上次同步</dt>
                <dd className="tabular-nums">
                  {snapshot.data.last_sync_at
                    ? formatMailTimestamp(snapshot.data.last_sync_at, displayZone)
                    : "尚未同步"}
                </dd>
              </dl>
              {snapshot.data.error ? (
                <p className="mt-3 rounded-lg border border-danger/35 bg-danger-soft/50 px-3 py-2 text-danger">
                  提示：{mailErrorMessage(snapshot.data.error)}
                </p>
              ) : null}
            </div>
            <p className="text-[11px] text-ink-muted">
              此视图仅用于只读核对来源状态；修改或同步请在「邮箱设置」中操作。
            </p>
          </div>
        ) : snapshot?.kind === "folder" && snapshot.data ? (
          <div className="space-y-3">
            {folderMissing ? (
              <div
                role="alert"
                className="flex items-start gap-2 rounded-xl border border-warning/35 bg-warning-soft/60 px-3.5 py-2.5 text-xs text-warning"
              >
                <AlertTriangle className="mt-0.5 size-4 shrink-0" />
                <span>此原邮箱文件夹已不存在，引用仍保留。</span>
              </div>
            ) : null}
            <div className="rounded-xl border border-line-subtle bg-input/50 p-4 text-xs">
              <p className="text-sm font-semibold text-ink">
                {snapshot.data.display_name}
              </p>
              <dl className="mt-3 grid grid-cols-[96px_minmax(0,1fr)] gap-x-2 gap-y-1.5 text-ink-secondary">
                <dt className="text-ink-muted">来源邮箱</dt>
                <dd>{accountLabel(snapshot.data.account_id)}</dd>
                <dt className="text-ink-muted">原邮箱文件夹 ID</dt>
                <dd className="font-mono break-all text-ink">
                  {snapshot.data.remote_id}
                </dd>
              </dl>
            </div>
            <p className="text-[11px] text-ink-muted">
              此视图仅用于只读核对来源文件夹信息，不会改动原邮箱。
            </p>
          </div>
        ) : null}
      </div>
    </Dialog>
  );
}
