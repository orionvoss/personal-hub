import { Monitor, ShieldAlert, Terminal } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Skeleton } from "@/components/ui/skeleton";
import { formatUnixInZone } from "@/core/format";
import { useHub } from "@/core/hub-context";
import type { OwnerSessionItem, OwnerSessionsResponse } from "@/core/types";

export function SessionsDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { sharedAuth, session, displayZone, notify } = useHub();
  const titleId = useId();

  const [rows, setRows] = useState<OwnerSessionItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [confirmTarget, setConfirmTarget] = useState<OwnerSessionItem | null>(
    null,
  );
  const [revoking, setRevoking] = useState(false);

  const handleOpenChange = (next: boolean) => {
    if (!next) {
      setConfirmTarget(null);
      setError("");
    }
    onOpenChange(next);
  };

  useEffect(() => {
    if (!open || !session || session.offline) return;
    let cancelled = false;
    queueMicrotask(() => {
      if (cancelled) return;
      setLoading(true);
      setError("");
    });
    sharedAuth
      .sharedApi<OwnerSessionsResponse>("/auth/sessions")
      .then((res) => {
        if (cancelled) return;
        setRows(res.sessions);
      })
      .catch((cause) => {
        if (cancelled) return;
        setRows([]);
        setError(cause instanceof Error ? cause.message : "无法读取登录会话。");
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open, sharedAuth, session]);

  const handleConfirmRevoke = async () => {
    const target = confirmTarget;
    if (!target || revoking) return;
    if (!session || session.offline || !navigator.onLine) {
      setConfirmTarget(null);
      setError("撤销会话需要联网，请恢复连接后重试。");
      return;
    }
    setRevoking(true);
    setError("");
    try {
      await sharedAuth.sharedApi("/auth/sessions/revoke", "POST", {
        id: target.id,
      });
      setRows((prev) => prev.filter((item) => item.id !== target.id));
      setConfirmTarget(null);
      notify(
        "success",
        "会话已撤销",
        `${target.program ? "程序" : "浏览器"}会话已立即失效。`,
      );
    } catch {
      setConfirmTarget(null);
      setError("撤销失败，请核对网络与会话后重试。");
    } finally {
      setRevoking(false);
    }
  };

  return (
    <>
      <Dialog
        open={open}
        onOpenChange={handleOpenChange}
        title="登录会话"
        description="查看当前有效的浏览器与程序会话。撤销其他会话后该凭据将立即失效。"
        titleId={titleId}
        className="w-[min(600px,calc(100vw-24px))]"
        footer={
          <Button variant="secondary" onClick={() => onOpenChange(false)}>
            关闭
          </Button>
        }
      >
        {error ? (
          <p role="alert" className="mb-3 text-xs text-danger">
            {error}
          </p>
        ) : null}

        {loading ? (
          <div className="space-y-2.5">
            <Skeleton className="h-[72px] w-full rounded-xl" />
            <Skeleton className="h-[72px] w-full rounded-xl" />
          </div>
        ) : rows.length === 0 ? (
          <EmptyState
            icon={<ShieldAlert />}
            title="暂无可展示的会话"
            description="请确认当前处于在线状态后重新打开。"
          />
        ) : (
          <ul className="space-y-2.5">
            {rows.map((item) => {
              const Icon = item.program ? Terminal : Monitor;
              return (
                <li
                  key={item.id}
                  className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-line-subtle bg-surface px-4 py-3"
                >
                  <div className="flex min-w-0 items-start gap-3">
                    <span className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-lg border border-line-subtle bg-elevated text-ink-secondary">
                      <Icon className="size-4" />
                    </span>
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-[13px] font-medium text-ink">
                          {item.program ? "程序会话" : "浏览器会话"}
                        </span>
                        {item.current ? (
                          <Badge variant="success">当前会话</Badge>
                        ) : (
                          <Badge variant="secondary">
                            {item.id.slice(0, 8)}
                          </Badge>
                        )}
                      </div>
                      <p className="mt-1 text-xs leading-relaxed text-ink-muted tabular-nums">
                        登录：{formatUnixInZone(item.created_at, displayZone)}
                        {" · "}
                        最近活动：{formatUnixInZone(item.last_seen, displayZone)}
                      </p>
                      <p className="text-[11px] text-ink-muted tabular-nums">
                        预计失效：{formatUnixInZone(item.expires_at, displayZone)}
                      </p>
                    </div>
                  </div>
                  {!item.current ? (
                    <Button
                      variant="destructive"
                      size="sm"
                      onClick={() => setConfirmTarget(item)}
                    >
                      撤销
                    </Button>
                  ) : null}
                </li>
              );
            })}
          </ul>
        )}
      </Dialog>

      <AlertDialog
        open={confirmTarget !== null}
        onOpenChange={(next) => {
          if (!next) setConfirmTarget(null);
        }}
        title="撤销此会话？"
        description={
          confirmTarget
            ? `撤销后该${confirmTarget.program ? "程序" : "浏览器"}会话（${confirmTarget.id.slice(0, 8)}）将立即失效，需重新使用访问密钥登录。`
            : ""
        }
        confirmLabel="确认撤销"
        destructive
        busy={revoking}
        onConfirm={handleConfirmRevoke}
      />
    </>
  );
}
