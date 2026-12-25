import { Pencil, Plus, Scale, Wallet } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { Skeleton } from "@/components/ui/skeleton";
import { formatExactAmount } from "./money";
import type { ExactAmount, FinanceAccountSnapshot } from "./types";

export function AccountsTab({
  accounts,
  balances,
  cacheLabel,
  loading,
  error,
  writeLocked,
  offline,
  onNewAccount,
  onEditAccount,
  onAdjustEndpoint,
  onRetry,
}: {
  accounts: FinanceAccountSnapshot[];
  balances: Record<string, ExactAmount | null>;
  cacheLabel: string;
  loading: boolean;
  error: string | null;
  writeLocked: boolean;
  offline: boolean;
  onNewAccount: () => void;
  onEditAccount: (accountId: string) => void;
  onAdjustEndpoint: (endpointId: string) => void;
  onRetry: () => void;
}) {
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-base font-semibold text-ink">账户</h2>
          <p className="text-xs text-ink-muted">
            每个账户最多支持 8 个币种，各币种精确余额独立派生与展示。
          </p>
        </div>
        <Button
          variant="primary"
          size="sm"
          disabled={writeLocked || offline}
          onClick={onNewAccount}
        >
          <Plus />
          <span>新建账户</span>
        </Button>
      </div>

      {cacheLabel ? (
        <p className="text-xs text-ink-muted tabular-nums">{cacheLabel}</p>
      ) : null}

      {loading && accounts.length === 0 ? (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          <Skeleton className="h-36 w-full rounded-xl" />
          <Skeleton className="h-36 w-full rounded-xl" />
        </div>
      ) : error && accounts.length === 0 ? (
        <EmptyState
          icon={<Wallet />}
          title={offline ? "当前离线，账户余额未缓存" : "账户加载失败"}
          description={error}
          action={
            <Button variant="outline" size="sm" onClick={onRetry}>
              重试
            </Button>
          }
        />
      ) : accounts.length === 0 ? (
        <EmptyState
          icon={<Wallet />}
          title="还没有账户"
          description="先新建账户与币种配置，再记录收支或转账。"
          action={
            <Button
              variant="primary"
              size="sm"
              disabled={writeLocked || offline}
              onClick={onNewAccount}
            >
              新建账户
            </Button>
          }
        />
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          {accounts.map((account) => {
            const data = account.data;
            if (!data) return null;
            return (
              <Card key={account.id}>
                <CardHeader>
                  <CardTitle className="min-w-0 truncate">
                    <Wallet className="size-4 shrink-0 text-accent" />
                    <span className="truncate">{data.name}</span>
                  </CardTitle>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={writeLocked || offline}
                    onClick={() => onEditAccount(account.id)}
                  >
                    <Pencil />
                    <span>编辑账户</span>
                  </Button>
                </CardHeader>
                <CardContent className="space-y-2.5">
                  {data.currencies.map((cur) => {
                    const balance = balances[cur.id];
                    const hasBalance = balance && typeof balance.exact === "string";
                    return (
                      <div
                        key={cur.id}
                        className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-line-subtle bg-input/60 px-3.5 py-2.5"
                      >
                        <div className="min-w-0 flex-1 space-y-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <Badge variant="accent">{cur.currency}</Badge>
                            <span className="text-[11px] text-ink-muted tabular-nums">
                              起始 {cur.start_date}
                            </span>
                            <span className="text-[11px] text-ink-muted tabular-nums">
                              · 初始 {formatExactAmount(cur.initial)}
                            </span>
                          </div>
                          <p
                            className={
                              hasBalance
                                ? "text-lg font-semibold tracking-tight text-ink tabular-nums"
                                : "text-xs text-ink-muted"
                            }
                          >
                            {hasBalance
                              ? `${formatExactAmount(balance.exact)} ${cur.currency}`
                              : balance === null
                                ? "开账起始日之前余额未知"
                                : "余额未知"}
                          </p>
                        </div>
                        <Button
                          variant="subtle"
                          size="sm"
                          disabled={writeLocked || offline}
                          onClick={() => onAdjustEndpoint(cur.id)}
                        >
                          <Scale />
                          <span>余额调整</span>
                        </Button>
                      </div>
                    );
                  })}
                </CardContent>
              </Card>
            );
          })}
        </div>
      )}
    </div>
  );
}
