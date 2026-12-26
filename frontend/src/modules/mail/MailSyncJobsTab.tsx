import { RefreshCw, Settings2 } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { cn } from "@/lib/utils";
import { formatMailUnix } from "./order";
import type { MailAccountSnapshot, MailSyncRun, MailSyncState } from "./types";
import { mailErrorMessage } from "./validation";

const STATE_LABELS: Record<MailSyncState, string> = {
  running: "同步中",
  complete: "已同步",
  failed: "失败",
  interrupted: "已中断",
};

const STATE_BADGE_VARIANT: Record<
  MailSyncState,
  "accent" | "success" | "destructive" | "warning"
> = {
  running: "accent",
  complete: "success",
  failed: "destructive",
  interrupted: "warning",
};

export function MailSyncJobsTab({
  runs,
  accounts,
  loadError,
  displayZone,
  canRefresh,
  online,
  accountLabel,
  onRefresh,
  onRetryAccount,
  onOpenSettings,
}: {
  runs: MailSyncRun[];
  accounts: MailAccountSnapshot[];
  loadError: string | null;
  displayZone: string;
  canRefresh: boolean;
  online: boolean;
  accountLabel: (id: string) => string;
  onRefresh: () => void;
  onRetryAccount: (accountId: string) => void;
  onOpenSettings: () => void;
}) {
  const canRetry = (accountId: string): boolean => {
    if (!online) return false;
    const source = accounts.find((item) => item.id === accountId);
    if (!source || source.deleted || !source.data) return false;
    if (!source.data.enabled || source.data.status !== "ready") return false;
    return !runs.some(
      (run) => run.account_id === accountId && run.state === "running",
    );
  };

  return (
    <section
      aria-labelledby="mail-operations-heading"
      className="space-y-4 rounded-xl border border-line-subtle bg-surface p-4 sm:p-5"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2
            id="mail-operations-heading"
            tabIndex={-1}
            className="text-base font-semibold text-ink outline-none"
          >
            同步记录
          </h2>
          <p className="mt-0.5 text-xs text-ink-muted">
            展示各来源邮箱最近一次显式同步任务状态；存在运行中任务时每 2.5 秒自动更新。
          </p>
        </div>
        <Button
          variant="outline"
          size="sm"
          disabled={!canRefresh}
          onClick={onRefresh}
        >
          <RefreshCw />
          <span>刷新结果</span>
        </Button>
      </div>

      {loadError ? (
        <p
          role="alert"
          className="rounded-lg border border-danger/35 bg-danger-soft/50 px-3 py-2 text-xs text-danger"
        >
          同步记录暂未加载：{loadError}
        </p>
      ) : null}

      {runs.length === 0 ? (
        <EmptyState
          icon={<RefreshCw />}
          title="暂无同步记录"
          description="前往「邮箱设置」点击「同步原邮箱」后将在此显示执行状态。"
        />
      ) : (
        <div className="space-y-2.5">
          {runs.map((run) => {
            const needsAttention =
              run.state === "failed" || run.state === "interrupted";
            const retryable = canRetry(run.account_id);
            return (
              <article
                key={`${run.account_id}:${run.request_id}`}
                data-attention={needsAttention ? "true" : undefined}
                className={cn(
                  "rounded-xl border border-line-subtle bg-input/40 p-4",
                  needsAttention && "border-l-[3px] border-l-danger",
                )}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-sm font-medium text-ink">
                      {accountLabel(run.account_id)}
                    </span>
                    <Badge variant={STATE_BADGE_VARIANT[run.state]}>
                      {STATE_LABELS[run.state]}
                    </Badge>
                  </div>
                  <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-ink-muted tabular-nums">
                    <span>开始：{formatMailUnix(run.started_at, displayZone)}</span>
                    {run.finished_at ? (
                      <span>
                        结束：{formatMailUnix(run.finished_at, displayZone)}
                      </span>
                    ) : null}
                  </div>
                </div>

                {run.error ? (
                  <p className="mt-2 break-words text-xs text-danger">
                    {mailErrorMessage(run.error)}
                  </p>
                ) : null}

                {needsAttention ? (
                  <div className="mt-3 flex flex-wrap items-center gap-2">
                    <Button
                      variant="primary"
                      size="sm"
                      disabled={!retryable}
                      onClick={() => onRetryAccount(run.account_id)}
                    >
                      <RefreshCw />
                      <span>重新同步邮箱</span>
                    </Button>
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={onOpenSettings}
                    >
                      <Settings2 />
                      <span>检查邮箱设置</span>
                    </Button>
                  </div>
                ) : null}
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}
