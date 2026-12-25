import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  History,
  Pencil,
  Plus,
  Repeat,
  RotateCw,
} from "lucide-react";
import { useMemo, useState, type FormEvent } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { StatusBanner } from "@/components/ui/toast";
import { cn } from "@/lib/utils";
import { formatExactAmount } from "./money";
import {
  DEFAULT_BILL_PERIOD_FILTER,
  type BillFilterStatus,
  type BillPeriodFilterState,
  type BillPeriodProjection,
  type BillPeriodStatus,
  type BillPeriodsResponse,
  type BillPlansResponse,
  type FinanceBillPlanSnapshot,
  type FinanceEndpointInfo,
} from "./types";
import { BILL_STATUS_LABELS, FINANCE_KIND_LABELS } from "./validation";

const PERIOD_STATUS_OPTIONS: SelectOption[] = [
  { value: "pending", label: "全部待处理（到期与逾期）" },
  { value: "due", label: "今天到期" },
  { value: "overdue", label: "逾期待处理" },
  { value: "future", label: "未来计划" },
  { value: "processed", label: "已处理（含跳过及交易已删除）" },
];

function periodBadgeVariant(
  status: BillPeriodStatus,
): "warning" | "destructive" | "secondary" | "success" | "outline" {
  switch (status) {
    case "due":
      return "warning";
    case "overdue":
      return "destructive";
    case "future":
      return "secondary";
    case "confirmed":
      return "success";
    case "skipped":
      return "outline";
    case "transaction_deleted":
      return "warning";
  }
}

export function BillsTab({
  periodsData,
  periodFilter,
  periodPageNumber,
  periodHasReturnTo,
  periodLoading,
  periodError,
  periodStale,
  plansData,
  plansIncludeDeleted,
  plansPageNumber,
  plansLoading,
  plansError,
  plansStale,
  knownPlans,
  endpoints,
  controlsLocked,
  writeLocked,
  offline,
  onQueryPeriods,
  onPagePeriods,
  onResetPeriods,
  onOpenPeriod,
  onQueryPlans,
  onPagePlans,
  onNewBill,
  onEditBill,
  onShowProcessedForPlan,
}: {
  periodsData: BillPeriodsResponse | null;
  periodFilter: BillPeriodFilterState;
  periodPageNumber: number;
  periodHasReturnTo: boolean;
  periodLoading: boolean;
  periodError: string | null;
  periodStale: boolean;
  plansData: BillPlansResponse | null;
  plansIncludeDeleted: boolean;
  plansPageNumber: number;
  plansLoading: boolean;
  plansError: string | null;
  plansStale: boolean;
  knownPlans: FinanceBillPlanSnapshot[];
  endpoints: FinanceEndpointInfo[];
  controlsLocked: boolean;
  writeLocked: boolean;
  offline: boolean;
  onQueryPeriods: (filter: BillPeriodFilterState) => void;
  onPagePeriods: (delta: -1 | 1) => void;
  onResetPeriods: () => void;
  onOpenPeriod: (period: BillPeriodProjection) => void;
  onQueryPlans: (includeDeleted: boolean) => void;
  onPagePlans: (delta: -1 | 1) => void;
  onNewBill: () => void;
  onEditBill: (planId: string) => void;
  onShowProcessedForPlan: (plan: FinanceBillPlanSnapshot) => void;
}) {
  const [draft, setDraft] = useState<BillPeriodFilterState>(periodFilter);
  const [prevPeriodFilterKey, setPrevPeriodFilterKey] = useState(() =>
    JSON.stringify(periodFilter),
  );
  const [extraOpen, setExtraOpen] = useState(false);
  const [includeDeletedDraft, setIncludeDeletedDraft] =
    useState(plansIncludeDeleted);
  const [prevIncludeDeleted, setPrevIncludeDeleted] =
    useState(plansIncludeDeleted);

  const periodFilterKey = JSON.stringify(periodFilter);
  if (periodFilterKey !== prevPeriodFilterKey) {
    setPrevPeriodFilterKey(periodFilterKey);
    setDraft(periodFilter);
  }
  if (plansIncludeDeleted !== prevIncludeDeleted) {
    setPrevIncludeDeleted(plansIncludeDeleted);
    setIncludeDeletedDraft(plansIncludeDeleted);
  }

  const endpointMap = useMemo(() => {
    const map = new Map<string, FinanceEndpointInfo>();
    for (const ep of endpoints) map.set(ep.id, ep);
    return map;
  }, [endpoints]);

  const planOptions = useMemo<SelectOption[]>(() => {
    const byId = new Map<string, FinanceBillPlanSnapshot>();
    for (const p of knownPlans) byId.set(p.id, p);
    for (const p of plansData?.plans ?? []) byId.set(p.id, p);

    const seen = new Set<string>();
    const duplicates = new Set<string>();
    for (const p of byId.values()) {
      const name = p.data?.revisions.at(-1)?.terms.name ?? "";
      if (seen.has(name)) duplicates.add(name);
      seen.add(name);
    }

    const items: SelectOption[] = [];
    for (const p of byId.values()) {
      const name = p.data?.revisions.at(-1)?.terms.name;
      const suffix = !name || duplicates.has(name) ? ` · ${p.id}` : "";
      items.push({
        value: p.id,
        label:
          (name || "已删除计划") + (p.data?.ended_on ? "（已结束）" : "") + suffix,
      });
    }
    items.sort((a, b) => a.label.localeCompare(b.label, "zh"));
    if (draft.plan_id && !byId.has(draft.plan_id)) {
      items.push({ value: draft.plan_id, label: `历史计划 · ${draft.plan_id}` });
    }
    return [{ value: "", label: "全部计划" }, ...items];
  }, [knownPlans, plansData, draft.plan_id]);

  const appliedPlanLabel = useMemo(() => {
    if (!periodFilter.plan_id) return "全部计划";
    const found = planOptions.find((o) => o.value === periodFilter.plan_id);
    return found?.label ?? `计划 ${periodFilter.plan_id}`;
  }, [planOptions, periodFilter.plan_id]);

  const handlePeriodSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (controlsLocked) return;
    onQueryPeriods({ ...draft });
  };

  const handlePlansSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (controlsLocked) return;
    onQueryPlans(includeDeletedDraft);
  };

  const statusText =
    PERIOD_STATUS_OPTIONS.find((o) => o.value === periodFilter.status)?.label ??
    periodFilter.status;

  const rangeText =
    periodFilter.start_date || periodFilter.end_date
      ? ` · 到期 ${periodFilter.start_date || "不限"} 至 ${periodFilter.end_date || "不限"}`
      : "";

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-base font-semibold text-ink">周期账单</h2>
          <p className="text-xs text-ink-muted">
            到期仅提示待处理；确认入账时才在同一事务内创建真实交易与账期处理事实。
          </p>
        </div>
        <Button
          variant="primary"
          size="sm"
          disabled={writeLocked || offline}
          onClick={onNewBill}
        >
          <Plus />
          <span>新建周期计划</span>
        </Button>
      </div>

      <div className="grid grid-cols-1 items-start gap-5 xl:grid-cols-[minmax(0,1.25fr)_minmax(0,1fr)]">
        <Card aria-label="待处理与处理记录">
          <CardHeader>
            <CardTitle>
              <History className="size-4 text-accent" />
              <span>待处理与处理记录（账期）</span>
            </CardTitle>
          </CardHeader>
          <CardContent className="space-y-4">
            <form
              onSubmit={handlePeriodSubmit}
              className="space-y-3 rounded-lg border border-line-subtle bg-input/50 p-3"
            >
              <div className="flex flex-wrap items-end gap-2.5">
                <div className="min-w-[200px] flex-1 space-y-1 text-xs font-medium text-ink-secondary">
                  <label htmlFor="bill-period-status">状态</label>
                  <Select
                    id="bill-period-status"
                    value={draft.status}
                    options={PERIOD_STATUS_OPTIONS}
                    disabled={controlsLocked}
                    onValueChange={(value) =>
                      setDraft((prev) => ({
                        ...prev,
                        status: value as BillFilterStatus,
                      }))
                    }
                  />
                </div>
                <Button
                  type="submit"
                  variant="primary"
                  size="sm"
                  disabled={controlsLocked}
                >
                  查询账期
                </Button>
              </div>

              <div>
                <button
                  type="button"
                  aria-expanded={extraOpen}
                  onClick={() => setExtraOpen((prev) => !prev)}
                  className="inline-flex cursor-pointer items-center gap-1 text-xs font-medium text-ink-secondary hover:text-ink"
                >
                  <ChevronDown
                    className={cn(
                      "size-3.5 transition-transform",
                      extraOpen && "rotate-180",
                    )}
                  />
                  <span>按计划与到期日筛选</span>
                </button>
                {extraOpen ? (
                  <div className="mt-2.5 grid grid-cols-1 gap-2.5 sm:grid-cols-3">
                    <div className="space-y-1 text-xs font-medium text-ink-secondary">
                      <label htmlFor="bill-filter-plan">周期计划</label>
                      <Select
                        id="bill-filter-plan"
                        value={draft.plan_id}
                        options={planOptions}
                        disabled={controlsLocked}
                        searchable
                        onValueChange={(value) =>
                          setDraft((prev) => ({ ...prev, plan_id: value }))
                        }
                      />
                    </div>
                    <label className="space-y-1 text-xs font-medium text-ink-secondary">
                      <span>到期日起（包含）</span>
                      <Input
                        type="date"
                        value={draft.start_date}
                        disabled={controlsLocked}
                        onChange={(e) =>
                          setDraft((prev) => ({
                            ...prev,
                            start_date: e.target.value,
                          }))
                        }
                      />
                    </label>
                    <label className="space-y-1 text-xs font-medium text-ink-secondary">
                      <span>到期日止（包含）</span>
                      <Input
                        type="date"
                        value={draft.end_date}
                        disabled={controlsLocked}
                        onChange={(e) =>
                          setDraft((prev) => ({
                            ...prev,
                            end_date: e.target.value,
                          }))
                        }
                      />
                    </label>
                  </div>
                ) : null}
              </div>
            </form>

            <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
              <div className="min-w-0 flex-1 space-y-0.5">
                <p className="font-medium text-ink">
                  {appliedPlanLabel} · {statusText}
                </p>
                {periodsData ? (
                  <p className="text-ink-muted tabular-nums">
                    第 {periodPageNumber} 页 · {periodsData.periods.length} 期
                    {periodsData.has_more ? " · 还有下一页" : " · 末页"} · 参考日期{" "}
                    {periodsData.reference.today} · 序列号{" "}
                    {periodsData.reference_sequence}
                    {rangeText}
                  </p>
                ) : null}
              </div>
              {periodHasReturnTo || periodFilter.plan_id ? (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={controlsLocked}
                  onClick={() => {
                    if (!periodHasReturnTo) {
                      setDraft({ ...DEFAULT_BILL_PERIOD_FILTER });
                    }
                    onResetPeriods();
                  }}
                >
                  {periodHasReturnTo ? "返回原账期列表" : "恢复全部待处理"}
                </Button>
              ) : null}
            </div>

            {periodStale ? (
              <StatusBanner
                tone="warning"
                action={
                  <Button
                    variant="primary"
                    size="sm"
                    disabled={controlsLocked}
                    onClick={() => onQueryPeriods({ ...periodFilter })}
                  >
                    <RotateCw />
                    <span>重刷第一页</span>
                  </Button>
                }
              >
                读取期间数据或参考日期已变化，请重刷账期第一页。
              </StatusBanner>
            ) : null}

            {periodLoading && !periodsData ? (
              <div className="space-y-2.5">
                <Skeleton className="h-20 w-full rounded-lg" />
                <Skeleton className="h-20 w-full rounded-lg" />
              </div>
            ) : periodError && !periodsData ? (
              <EmptyState
                title="账期查询失败"
                description={periodError}
                action={
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={controlsLocked}
                    onClick={() => onQueryPeriods({ ...periodFilter })}
                  >
                    重新读取第一页
                  </Button>
                }
              />
            ) : periodsData && periodsData.periods.length === 0 ? (
              <EmptyState
                title="此范围没有账期"
                description="可切换状态或调整到期日期区间。"
              />
            ) : (
              <div className="space-y-2.5">
                {periodsData?.periods.map((period) => {
                  const actionable =
                    period.status === "due" || period.status === "overdue";
                  const tx = period.transaction;
                  return (
                    <div
                      key={period.id}
                      className="space-y-2 rounded-lg border border-line-subtle bg-input/50 p-3.5"
                    >
                      <div className="flex flex-wrap items-start justify-between gap-2">
                        <div className="min-w-0 space-y-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="truncate text-[13px] font-semibold text-ink">
                              {period.terms.name}
                            </span>
                            <Badge variant="outline" className="tabular-nums">
                              {period.month}
                            </Badge>
                            <Badge variant={periodBadgeVariant(period.status)}>
                              {BILL_STATUS_LABELS[period.status]}
                            </Badge>
                          </div>
                          <p className="text-xs text-ink-muted tabular-nums">
                            到期 {period.due_date} · 计划{" "}
                            {formatExactAmount(period.terms.amount)}{" "}
                            {period.terms.currency} ·{" "}
                            {FINANCE_KIND_LABELS[period.terms.kind]}
                          </p>
                        </div>
                        <Button
                          variant={actionable ? "primary" : "outline"}
                          size="sm"
                          disabled={writeLocked || (actionable && offline)}
                          onClick={() => onOpenPeriod(period)}
                        >
                          {actionable ? "确认入账…" : "查看详情"}
                        </Button>
                      </div>

                      {tx && !tx.deleted && tx.data ? (
                        <div className="rounded-md border border-line-subtle/70 bg-surface px-3 py-2 text-xs text-ink-secondary tabular-nums">
                          <span>
                            当前实际 {FINANCE_KIND_LABELS[tx.data.kind]} ·{" "}
                            {tx.data.date}
                          </span>
                          {tx.data.from ? (
                            <span className="ml-2 text-danger">
                              付款 {formatExactAmount(tx.data.from.amount)}{" "}
                              {endpointMap.get(tx.data.from.endpoint)?.currency ??
                                ""}
                            </span>
                          ) : null}
                          {tx.data.to ? (
                            <span className="ml-2 text-success">
                              收款 {formatExactAmount(tx.data.to.amount)}{" "}
                              {endpointMap.get(tx.data.to.endpoint)?.currency ??
                                ""}
                            </span>
                          ) : null}
                        </div>
                      ) : period.status === "transaction_deleted" ? (
                        <p className="text-xs text-warning">
                          关联真实交易已永久删除；原账期处理事实保留。
                        </p>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            )}

            {periodsData && (periodPageNumber > 1 || periodsData.has_more) ? (
              <div className="flex items-center justify-between gap-2 pt-1">
                <Button
                  variant="outline"
                  size="sm"
                  disabled={controlsLocked || periodPageNumber < 2}
                  onClick={() => onPagePeriods(-1)}
                >
                  <ChevronLeft />
                  <span>上一页账期</span>
                </Button>
                <span className="text-xs text-ink-muted tabular-nums">
                  第 {periodPageNumber} 页
                </span>
                <Button
                  variant="outline"
                  size="sm"
                  disabled={controlsLocked || !periodsData.has_more}
                  onClick={() => onPagePeriods(1)}
                >
                  <span>下一页账期</span>
                  <ChevronRight />
                </Button>
              </div>
            ) : null}
          </CardContent>
        </Card>

        <Card aria-label="周期计划">
          <CardHeader>
            <CardTitle>
              <Repeat className="size-4 text-accent" />
              <span>周期计划</span>
            </CardTitle>
          </CardHeader>
          <CardContent className="space-y-4">
            <form
              onSubmit={handlePlansSubmit}
              className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-line-subtle bg-input/50 px-3 py-2.5"
            >
              <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-ink-secondary">
                <Switch
                  checked={includeDeletedDraft}
                  disabled={controlsLocked}
                  onCheckedChange={(checked) => {
                    setIncludeDeletedDraft(checked);
                    onQueryPlans(checked);
                  }}
                />
                <span>包含已删除计划</span>
              </label>
              <Button
                type="submit"
                variant="outline"
                size="sm"
                disabled={controlsLocked}
              >
                查询计划
              </Button>
            </form>

            {plansStale ? (
              <StatusBanner
                tone="warning"
                action={
                  <Button
                    variant="primary"
                    size="sm"
                    disabled={controlsLocked}
                    onClick={() => onQueryPlans(plansIncludeDeleted)}
                  >
                    <RotateCw />
                    <span>重刷第一页</span>
                  </Button>
                }
              >
                读取期间计划列表已变化，请重刷第一页。
              </StatusBanner>
            ) : null}

            {plansLoading && !plansData ? (
              <div className="space-y-2.5">
                <Skeleton className="h-20 w-full rounded-lg" />
                <Skeleton className="h-20 w-full rounded-lg" />
              </div>
            ) : plansError && !plansData ? (
              <EmptyState
                title="计划查询失败"
                description={plansError}
                action={
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={controlsLocked}
                    onClick={() => onQueryPlans(plansIncludeDeleted)}
                  >
                    重新读取第一页
                  </Button>
                }
              />
            ) : plansData && plansData.plans.length === 0 ? (
              <EmptyState
                title="还没有周期计划"
                description="可点击右上角「新建周期计划」添加每月固定收支。"
              />
            ) : (
              <div className="space-y-2.5">
                {plansData?.plans.map((plan) => {
                  const latest = plan.data?.revisions.at(-1);
                  return (
                    <div
                      key={plan.id}
                      className="space-y-2 rounded-lg border border-line-subtle bg-input/50 p-3.5"
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-[13px] font-semibold text-ink">
                          {plan.deleted
                            ? "已删除计划"
                            : latest?.terms.name ?? "周期计划"}
                        </span>
                        {plan.deleted ? (
                          <Badge variant="destructive">已删除</Badge>
                        ) : plan.data?.ended_on ? (
                          <Badge variant="secondary">
                            已结束 · {plan.data.ended_on}
                          </Badge>
                        ) : null}
                      </div>
                      <p className="font-mono text-[11px] break-all text-ink-muted">
                        计划 ID {plan.id}
                      </p>
                      {!plan.deleted && latest ? (
                        <p className="text-xs text-ink-secondary tabular-nums">
                          {plan.data?.ended_on
                            ? `已结束（${plan.data.ended_on}）`
                            : `每月 ${latest.terms.day} 日`}{" "}
                          · 自 {latest.from_month} 起 ·{" "}
                          {formatExactAmount(latest.terms.amount)}{" "}
                          {latest.terms.currency} ·{" "}
                          {FINANCE_KIND_LABELS[latest.terms.kind]}
                        </p>
                      ) : null}
                      <div className="flex flex-wrap items-center gap-2 pt-1">
                        {!plan.deleted ? (
                          <Button
                            variant="outline"
                            size="sm"
                            disabled={writeLocked || offline}
                            onClick={() => onEditBill(plan.id)}
                          >
                            <Pencil />
                            <span>查看 / 编辑计划</span>
                          </Button>
                        ) : null}
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={controlsLocked}
                          onClick={() => onShowProcessedForPlan(plan)}
                        >
                          <History />
                          <span>查看已处理期</span>
                        </Button>
                      </div>
                    </div>
                  );
                })}
                {plansData ? (
                  <p className="text-xs text-ink-muted tabular-nums">
                    第 {plansPageNumber} 页 · {plansData.plans.length} 个计划
                    {plansData.has_more ? "，还有下一页。" : "，已到末页。"}
                  </p>
                ) : null}
              </div>
            )}

            {plansData && (plansPageNumber > 1 || plansData.has_more) ? (
              <div className="flex items-center justify-between gap-2 pt-1">
                <Button
                  variant="outline"
                  size="sm"
                  disabled={controlsLocked || plansPageNumber < 2}
                  onClick={() => onPagePlans(-1)}
                >
                  <ChevronLeft />
                  <span>上一页计划</span>
                </Button>
                <span className="text-xs text-ink-muted tabular-nums">
                  第 {plansPageNumber} 页
                </span>
                <Button
                  variant="outline"
                  size="sm"
                  disabled={controlsLocked || !plansData.has_more}
                  onClick={() => onPagePlans(1)}
                >
                  <span>下一页计划</span>
                  <ChevronRight />
                </Button>
              </div>
            ) : null}
          </CardContent>
        </Card>
      </div>
    </div>
  );
}
