import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  PieChart,
  Plus,
} from "lucide-react";
import { useMemo, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";
import {
  computeBudgetMetrics,
  formatExactAmount,
  isValidIsoMonth,
  shiftIsoMonth,
} from "./money";
import type {
  FinanceMonthCurrencySummary,
  FinanceMonthResponse,
  FinanceReference,
} from "./types";
import { FINANCE_KIND_LABELS } from "./validation";

function healthBadgeVariant(
  state: "normal" | "near" | "exhausted" | "over",
): "success" | "warning" | "destructive" {
  switch (state) {
    case "normal":
      return "success";
    case "near":
    case "exhausted":
      return "warning";
    case "over":
      return "destructive";
  }
}

export function BudgetsTab({
  month,
  data,
  reference,
  cacheLabel,
  loading,
  error,
  controlsLocked,
  writeLocked,
  offline,
  onSelectMonth,
  onNewBudget,
  onEditBudget,
}: {
  month: string;
  data: FinanceMonthResponse | null;
  reference: FinanceReference | null;
  cacheLabel: string;
  loading: boolean;
  error: string | null;
  controlsLocked: boolean;
  writeLocked: boolean;
  offline: boolean;
  onSelectMonth: (nextMonth: string) => void;
  onNewBudget: () => void;
  onEditBudget: (summary: FinanceMonthCurrencySummary) => void;
}) {
  const [expandedCurrencies, setExpandedCurrencies] = useState<Set<string>>(
    () => new Set(),
  );

  const visibleCurrencies = useMemo(() => {
    if (!data) return [];
    const used = new Set(data.categories.map((entry) => entry.currency));
    return data.currencies.filter(
      (item) => Boolean(item.budget) || used.has(item.currency),
    );
  }, [data]);

  const canCreateBudget =
    !writeLocked &&
    !offline &&
    data?.month === month &&
    data.currencies.some((item) => !item.budget);

  const toggleCurrency = (currency: string) => {
    setExpandedCurrencies((prev) => {
      const next = new Set(prev);
      if (next.has(currency)) next.delete(currency);
      else next.add(currency);
      return next;
    });
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-col gap-3 lg:flex-row lg:items-end lg:justify-between">
        <div>
          <h2 className="text-base font-semibold text-ink">预算与汇总</h2>
          <p className="text-xs text-ink-muted">
            收支、净额与预算严格按月、按币种独立计算，绝不跨币种相加。
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex items-center gap-1 rounded-lg border border-line-subtle bg-input p-1">
            <Button
              variant="ghost"
              size="sm"
              disabled={controlsLocked || !isValidIsoMonth(month)}
              onClick={() => onSelectMonth(shiftIsoMonth(month, -1))}
            >
              <ChevronLeft />
              <span>上月</span>
            </Button>
            <Input
              type="month"
              min="0001-01"
              max="9999-12"
              aria-label="选择月份"
              value={month}
              disabled={controlsLocked}
              onChange={(e) => {
                const value = e.target.value;
                if (isValidIsoMonth(value)) onSelectMonth(value);
              }}
              className="h-8 w-[142px] border-0 bg-surface text-center tabular-nums"
            />
            <Button
              variant="ghost"
              size="sm"
              disabled={controlsLocked || !isValidIsoMonth(month)}
              onClick={() => onSelectMonth(shiftIsoMonth(month, 1))}
            >
              <span>下月</span>
              <ChevronRight />
            </Button>
          </div>
          <Button
            variant="outline"
            size="sm"
            disabled={controlsLocked || !reference}
            onClick={() => {
              if (reference) onSelectMonth(reference.today.slice(0, 7));
            }}
          >
            回到本月
          </Button>
          <Button
            variant="primary"
            size="sm"
            disabled={!canCreateBudget}
            onClick={onNewBudget}
          >
            <Plus />
            <span>新建预算</span>
          </Button>
        </div>
      </div>

      {cacheLabel ? (
        <p className="text-xs text-ink-muted tabular-nums">{cacheLabel}</p>
      ) : null}

      {loading && !data ? (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          <Skeleton className="h-44 w-full rounded-xl" />
          <Skeleton className="h-44 w-full rounded-xl" />
        </div>
      ) : error && !data ? (
        <EmptyState
          icon={<PieChart />}
          title="所选月份不可用"
          description={error}
          action={
            <Button
              variant="outline"
              size="sm"
              disabled={controlsLocked || !isValidIsoMonth(month)}
              onClick={() => onSelectMonth(month)}
            >
              重试读取
            </Button>
          }
        />
      ) : visibleCurrencies.length === 0 ? (
        <EmptyState
          icon={<PieChart />}
          title="本月还没有收支或预算"
          description="可点击右上角「新建预算」设置该月某个币种的精确支出上限。"
        />
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          {visibleCurrencies.map((item) => {
            const categoriesForCurrency =
              data?.categories.filter((c) => c.currency === item.currency) ?? [];
            const expanded = expandedCurrencies.has(item.currency);
            const budgetData = item.budget?.data;
            const metrics =
              budgetData && item.remaining
                ? computeBudgetMetrics(
                    item.budget_used.exact,
                    budgetData.limit,
                    item.remaining.exact,
                  )
                : null;
            const progressClass = metrics
              ? `hub-budget-progress hub-budget-${metrics.state}`
              : "hub-budget-progress";

            return (
              <Card key={item.currency}>
                <CardHeader>
                  <CardTitle>
                    <Badge variant="accent" className="text-xs">
                      {item.currency}
                    </Badge>
                    {metrics ? (
                      <Badge variant={healthBadgeVariant(metrics.state)}>
                        {metrics.stateLabel}
                      </Badge>
                    ) : null}
                  </CardTitle>
                  <Button
                    variant={item.budget ? "outline" : "subtle"}
                    size="sm"
                    disabled={writeLocked || offline}
                    onClick={() => onEditBudget(item)}
                  >
                    {item.budget ? "编辑预算" : "设置预算"}
                  </Button>
                </CardHeader>
                <CardContent className="space-y-4">
                  <dl className="grid grid-cols-3 gap-2 rounded-lg border border-line-subtle bg-input/50 p-3 text-xs tabular-nums">
                    <div>
                      <dt className="text-ink-muted">收入</dt>
                      <dd className="mt-1 text-sm font-semibold text-success">
                        {formatExactAmount(item.income.exact)}
                      </dd>
                    </div>
                    <div>
                      <dt className="text-ink-muted">支出</dt>
                      <dd className="mt-1 text-sm font-semibold text-danger">
                        {formatExactAmount(item.expense.exact)}
                      </dd>
                    </div>
                    <div>
                      <dt className="text-ink-muted">净额</dt>
                      <dd className="mt-1 text-sm font-semibold text-ink">
                        {formatExactAmount(item.net.exact)}
                      </dd>
                    </div>
                  </dl>

                  {budgetData && metrics ? (
                    <div className="space-y-2">
                      <progress
                        className={progressClass}
                        max={1000}
                        value={metrics.progressPermille}
                        aria-label={`${item.currency} 预算使用进度`}
                      />
                      <div className="flex flex-wrap items-center justify-between gap-2 text-xs tabular-nums">
                        <span className="text-ink-secondary">
                          {metrics.percentLabel} · 已用{" "}
                          {formatExactAmount(item.budget_used.exact)} /{" "}
                          {formatExactAmount(budgetData.limit)}
                        </span>
                        <span
                          className={
                            metrics.over
                              ? "font-semibold text-danger"
                              : "font-semibold text-ink"
                          }
                        >
                          {metrics.over ? "超支 " : "剩余 "}
                          {metrics.diffExact} {item.currency}
                        </span>
                      </div>
                    </div>
                  ) : (
                    <p className="text-xs text-ink-muted">未设置预算</p>
                  )}

                  {categoriesForCurrency.length > 0 ? (
                    <div className="border-t border-line-subtle pt-3">
                      <button
                        type="button"
                        aria-expanded={expanded}
                        onClick={() => toggleCurrency(item.currency)}
                        className="inline-flex cursor-pointer items-center gap-1 text-xs font-medium text-ink-secondary hover:text-ink"
                      >
                        <ChevronDown
                          className={cn(
                            "size-3.5 transition-transform",
                            expanded && "rotate-180",
                          )}
                        />
                        <span>分类汇总（{categoriesForCurrency.length}）</span>
                      </button>
                      {expanded ? (
                        <ul className="mt-2 space-y-1.5 rounded-lg border border-line-subtle bg-input/40 p-2.5 text-xs tabular-nums">
                          {categoriesForCurrency.map((cat) => (
                            <li
                              key={`${cat.kind}:${cat.category}`}
                              className="flex items-center justify-between gap-2"
                            >
                              <span className="min-w-0 truncate text-ink-secondary">
                                {FINANCE_KIND_LABELS[cat.kind]} /{" "}
                                {cat.category || "未分类"}
                              </span>
                              <span
                                className={
                                  cat.kind === "income"
                                    ? "shrink-0 font-medium text-success"
                                    : "shrink-0 font-medium text-danger"
                                }
                              >
                                {formatExactAmount(cat.amount.exact)}
                              </span>
                            </li>
                          ))}
                        </ul>
                      ) : null}
                    </div>
                  ) : null}
                </CardContent>
              </Card>
            );
          })}
        </div>
      )}
    </div>
  );
}
