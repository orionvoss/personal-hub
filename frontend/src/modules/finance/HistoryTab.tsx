import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  CopyPlus,
  Filter,
  Plus,
  RotateCw,
  X,
} from "lucide-react";
import { useMemo, useState, type FormEvent } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusBanner } from "@/components/ui/toast";
import { cn } from "@/lib/utils";
import { formatExactAmount, isValidIsoDate, parseExactMoney, utf8Bytes } from "./money";
import {
  ALL_TRANSACTION_TYPES,
  DEFAULT_HISTORY_FILTER,
  type FinanceAccountSnapshot,
  type FinanceCurrencyCode,
  type FinanceEndpointInfo,
  type FinanceTransactionKind,
  type FinanceTransactionSnapshot,
  type FinanceTransactionsResponse,
  type HistoryFilterState,
} from "./types";
import { FINANCE_CURRENCIES, FINANCE_KIND_LABELS } from "./validation";

const ALL_CATEGORY_VALUE = "__all__";
const CATEGORY_PREFIX = "v:";

const CURRENCY_OPTIONS: SelectOption[] = FINANCE_CURRENCIES.map((code) => ({
  value: code,
  label: code,
}));

const AMOUNT_MODE_OPTIONS: SelectOption[] = [
  { value: "range", label: "含边界范围" },
  { value: "exact", label: "精确值" },
];

export function isHistoryFiltered(filter: HistoryFilterState): boolean {
  if (
    filter.start_date ||
    filter.end_date ||
    filter.account ||
    filter.category !== null ||
    filter.note ||
    filter.min_amount ||
    filter.max_amount ||
    filter.exact_amount
  ) {
    return true;
  }
  if (filter.types.length !== ALL_TRANSACTION_TYPES.length) return true;
  return ALL_TRANSACTION_TYPES.some((t) => !filter.types.includes(t));
}

function validateFilterDraft(draft: HistoryFilterState): string | null {
  if (draft.start_date && !isValidIsoDate(draft.start_date)) {
    return "开始日期格式无效。";
  }
  if (draft.end_date && !isValidIsoDate(draft.end_date)) {
    return "结束日期格式无效。";
  }
  if (draft.start_date && draft.end_date && draft.start_date > draft.end_date) {
    return "结束日期不能早于开始日期。";
  }
  if (utf8Bytes(draft.note) > 256) {
    return "备注关键词最多 256 字节。";
  }
  if (draft.amount_mode === "exact") {
    if (!draft.exact_amount.trim()) return "请填写精确金额。";
    const parsed = parseExactMoney(draft.exact_amount.trim());
    if (!parsed.ok) return "精确金额格式无效（最多八位有效小数）。";
  } else {
    const min = draft.min_amount.trim();
    const max = draft.max_amount.trim();
    const minParsed = min ? parseExactMoney(min) : null;
    const maxParsed = max ? parseExactMoney(max) : null;
    if (minParsed && !minParsed.ok) {
      return "金额下限格式无效（最多八位有效小数）。";
    }
    if (maxParsed && !maxParsed.ok) {
      return "金额上限格式无效（最多八位有效小数）。";
    }
    if (
      minParsed?.ok &&
      maxParsed?.ok &&
      minParsed.scaled > maxParsed.scaled
    ) {
      return "金额条件无效，范围包含两端，不能倒置。";
    }
  }
  return null;
}

function kindBadgeVariant(
  kind: FinanceTransactionKind,
): "success" | "destructive" | "accent" | "warning" {
  switch (kind) {
    case "income":
      return "success";
    case "expense":
      return "destructive";
    case "transfer":
      return "accent";
    case "adjustment":
      return "warning";
  }
}

export function HistoryTab({
  data,
  offset,
  appliedFilter,
  accounts,
  endpoints,
  categories,
  loading,
  error,
  staleSequence,
  readingLabel,
  controlsLocked,
  writeLocked,
  offline,
  onApplyFilter,
  onPage,
  onRefreshFirst,
  onNewTransaction,
  onNewAccount,
  onOpenDetail,
  onReuseTransaction,
  onReconnect,
}: {
  data: FinanceTransactionsResponse | null;
  offset: number;
  appliedFilter: HistoryFilterState;
  accounts: FinanceAccountSnapshot[];
  endpoints: FinanceEndpointInfo[];
  categories: string[];
  loading: boolean;
  error: string | null;
  staleSequence: boolean;
  readingLabel: string;
  controlsLocked: boolean;
  writeLocked: boolean;
  offline: boolean;
  onApplyFilter: (filter: HistoryFilterState) => void;
  onPage: (delta: number) => void;
  onRefreshFirst: () => void;
  onNewTransaction: () => void;
  onNewAccount: () => void;
  onOpenDetail: (snapshot: FinanceTransactionSnapshot) => void;
  onReuseTransaction: (snapshot: FinanceTransactionSnapshot) => void;
  onReconnect: () => void;
}) {
  const [filterOpen, setFilterOpen] = useState(false);
  const [draft, setDraft] = useState<HistoryFilterState>(appliedFilter);
  const [prevAppliedKey, setPrevAppliedKey] = useState(() =>
    JSON.stringify(appliedFilter),
  );
  const [draftError, setDraftError] = useState<string | null>(null);
  const [readingOpen, setReadingOpen] = useState(false);

  const appliedKey = JSON.stringify(appliedFilter);
  if (appliedKey !== prevAppliedKey) {
    setPrevAppliedKey(appliedKey);
    setDraft({ ...appliedFilter, types: [...appliedFilter.types] });
    setDraftError(null);
  }

  const filtered = isHistoryFiltered(appliedFilter);

  const endpointMap = useMemo(() => {
    const map = new Map<string, FinanceEndpointInfo>();
    for (const ep of endpoints) map.set(ep.id, ep);
    return map;
  }, [endpoints]);

  const accountNameMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const acc of accounts) {
      if (acc.data) map.set(acc.id, acc.data.name);
    }
    return map;
  }, [accounts]);

  const accountOptions = useMemo<SelectOption[]>(() => {
    const opts: SelectOption[] = [{ value: "", label: "全部账户" }];
    for (const acc of accounts) {
      if (!acc.data) continue;
      opts.push({
        value: acc.id,
        label: acc.data.name,
        hint: acc.data.currencies.map((c) => c.currency).join(" / "),
      });
    }
    if (
      draft.account &&
      !opts.some((opt) => opt.value === draft.account)
    ) {
      opts.push({ value: draft.account, label: `原账户 · ${draft.account}` });
    }
    return opts;
  }, [accounts, draft.account]);

  const categoryOptions = useMemo<SelectOption[]>(() => {
    const opts: SelectOption[] = [{ value: ALL_CATEGORY_VALUE, label: "全部" }];
    const known = new Set<string>();
    for (const c of categories) {
      known.add(c);
      opts.push({ value: `${CATEGORY_PREFIX}${c}`, label: c || "未分类" });
    }
    if (draft.category !== null && !known.has(draft.category)) {
      opts.push({
        value: `${CATEGORY_PREFIX}${draft.category}`,
        label: draft.category || "未分类",
      });
    }
    return opts;
  }, [categories, draft.category]);

  const chips = useMemo(() => {
    const list: { key: string; label: string; remove: () => void }[] = [];
    if (appliedFilter.start_date || appliedFilter.end_date) {
      list.push({
        key: "date",
        label: `${appliedFilter.start_date || "不限"} 至 ${appliedFilter.end_date || "不限"}`,
        remove: () =>
          onApplyFilter({ ...appliedFilter, start_date: "", end_date: "" }),
      });
    }
    if (appliedFilter.account) {
      list.push({
        key: "account",
        label: `账户 ${accountNameMap.get(appliedFilter.account) ?? "原账户"}`,
        remove: () => onApplyFilter({ ...appliedFilter, account: "" }),
      });
    }
    if (appliedFilter.category !== null) {
      list.push({
        key: "category",
        label: `分类 ${appliedFilter.category || "未分类"}`,
        remove: () => onApplyFilter({ ...appliedFilter, category: null }),
      });
    }
    if (appliedFilter.note) {
      list.push({
        key: "note",
        label: `备注 ${appliedFilter.note}`,
        remove: () => onApplyFilter({ ...appliedFilter, note: "" }),
      });
    }
    if (
      appliedFilter.exact_amount ||
      appliedFilter.min_amount ||
      appliedFilter.max_amount
    ) {
      const text =
        appliedFilter.amount_mode === "exact" && appliedFilter.exact_amount
          ? `${appliedFilter.currency} ${appliedFilter.exact_amount}`
          : `${appliedFilter.currency} ${appliedFilter.min_amount || "不限"} 至 ${appliedFilter.max_amount || "不限"}`;
      list.push({
        key: "amount",
        label: text,
        remove: () =>
          onApplyFilter({
            ...appliedFilter,
            amount_mode: "range",
            min_amount: "",
            max_amount: "",
            exact_amount: "",
          }),
      });
    }
    if (
      appliedFilter.types.length !== ALL_TRANSACTION_TYPES.length ||
      ALL_TRANSACTION_TYPES.some((t) => !appliedFilter.types.includes(t))
    ) {
      const names = appliedFilter.types.length
        ? appliedFilter.types.map((t) => FINANCE_KIND_LABELS[t]).join("、")
        : "未选择";
      list.push({
        key: "types",
        label: `类型 ${names}`,
        remove: () =>
          onApplyFilter({ ...appliedFilter, types: [...ALL_TRANSACTION_TYPES] }),
      });
    }
    return list;
  }, [appliedFilter, accountNameMap, onApplyFilter]);

  const grouped = useMemo(() => {
    const groups: { date: string; rows: FinanceTransactionSnapshot[] }[] = [];
    for (const item of data?.transactions ?? []) {
      const date = item.data?.date ?? "";
      const prev = groups.at(-1);
      if (prev && prev.date === date) {
        prev.rows.push(item);
      } else {
        groups.push({ date, rows: [item] });
      }
    }
    return groups;
  }, [data]);

  const toggleFilterPanel = () => {
    if (!filterOpen) {
      setDraft({ ...appliedFilter, types: [...appliedFilter.types] });
      setDraftError(null);
    }
    setFilterOpen((prev) => !prev);
  };

  const toggleType = (kind: FinanceTransactionKind) => {
    setDraftError(null);
    setDraft((prev) => {
      const exists = prev.types.includes(kind);
      const types = exists
        ? prev.types.filter((t) => t !== kind)
        : [...prev.types, kind];
      return { ...prev, types };
    });
  };

  const handleSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (controlsLocked) return;
    const message = validateFilterDraft(draft);
    if (message) {
      setDraftError(message);
      return;
    }
    setDraftError(null);
    const normalized: HistoryFilterState = {
      ...draft,
      note: draft.note.trim(),
      min_amount:
        draft.amount_mode === "range" ? draft.min_amount.trim() : "",
      max_amount:
        draft.amount_mode === "range" ? draft.max_amount.trim() : "",
      exact_amount:
        draft.amount_mode === "exact" ? draft.exact_amount.trim() : "",
      types: [...draft.types],
    };
    setFilterOpen(false);
    onApplyFilter(normalized);
  };

  const handleReset = () => {
    setDraft({ ...DEFAULT_HISTORY_FILTER, types: [...ALL_TRANSACTION_TYPES] });
    setDraftError(null);
    setFilterOpen(false);
    onApplyFilter({ ...DEFAULT_HISTORY_FILTER, types: [...ALL_TRANSACTION_TYPES] });
  };

  const currentPage = Math.floor(offset / 25) + 1;
  const totalPages = data ? Math.max(1, Math.ceil(data.total / 25)) : 1;

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-base font-semibold text-ink">流水明细</h2>
          <p className="text-xs text-ink-muted">
            按业务日期分组，每页 25 笔；翻页锚定同一读取序列号。
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant={filtered ? "subtle" : "outline"}
            size="sm"
            disabled={controlsLocked}
            aria-expanded={filterOpen}
            onClick={toggleFilterPanel}
          >
            <Filter />
            <span>{filtered ? "筛选（已启用）" : "筛选"}</span>
          </Button>
          <Button
            variant="primary"
            size="sm"
            disabled={writeLocked || offline}
            onClick={onNewTransaction}
          >
            <Plus />
            <span>记一笔</span>
          </Button>
        </div>
      </div>

      {filterOpen ? (
        <form
          onSubmit={handleSubmit}
          className="space-y-4 rounded-xl border border-line-subtle bg-surface p-4"
        >
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>开始日期</span>
              <Input
                type="date"
                value={draft.start_date}
                disabled={controlsLocked}
                onChange={(e) =>
                  setDraft((prev) => ({ ...prev, start_date: e.target.value }))
                }
              />
            </label>
            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>结束日期</span>
              <Input
                type="date"
                value={draft.end_date}
                disabled={controlsLocked}
                onChange={(e) =>
                  setDraft((prev) => ({ ...prev, end_date: e.target.value }))
                }
              />
            </label>
            <div className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <label htmlFor="history-filter-account">账户</label>
              <Select
                id="history-filter-account"
                value={draft.account}
                options={accountOptions}
                disabled={controlsLocked}
                onValueChange={(value) =>
                  setDraft((prev) => ({ ...prev, account: value }))
                }
              />
            </div>
            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>备注搜索</span>
              <Input
                type="search"
                maxLength={256}
                placeholder="字面子串搜索…"
                value={draft.note}
                disabled={controlsLocked}
                onChange={(e) =>
                  setDraft((prev) => ({ ...prev, note: e.target.value }))
                }
              />
            </label>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-5">
            <div className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <label htmlFor="history-filter-category">分类</label>
              <Select
                id="history-filter-category"
                value={
                  draft.category === null
                    ? ALL_CATEGORY_VALUE
                    : `${CATEGORY_PREFIX}${draft.category}`
                }
                options={categoryOptions}
                disabled={controlsLocked}
                searchable
                onValueChange={(value) =>
                  setDraft((prev) => ({
                    ...prev,
                    category:
                      value === ALL_CATEGORY_VALUE
                        ? null
                        : value.slice(CATEGORY_PREFIX.length),
                  }))
                }
              />
            </div>
            <div className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <label htmlFor="history-filter-currency">金额币种</label>
              <Select
                id="history-filter-currency"
                value={draft.currency}
                options={CURRENCY_OPTIONS}
                disabled={controlsLocked}
                onValueChange={(value) =>
                  setDraft((prev) => ({
                    ...prev,
                    currency: value as FinanceCurrencyCode,
                  }))
                }
              />
            </div>
            <div className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <label htmlFor="history-filter-mode">金额模式</label>
              <Select
                id="history-filter-mode"
                value={draft.amount_mode}
                options={AMOUNT_MODE_OPTIONS}
                disabled={controlsLocked}
                onValueChange={(value) => {
                  const mode = value as "range" | "exact";
                  setDraft((prev) => ({
                    ...prev,
                    amount_mode: mode,
                    exact_amount:
                      mode === "exact"
                        ? prev.exact_amount || prev.min_amount
                        : "",
                    min_amount:
                      mode === "range"
                        ? prev.min_amount || prev.exact_amount
                        : "",
                  }));
                }}
              />
            </div>
            {draft.amount_mode === "exact" ? (
              <label className="space-y-1.5 text-xs font-medium text-ink-secondary sm:col-span-2">
                <span>精确金额</span>
                <Input
                  inputMode="decimal"
                  placeholder="例如 12.34567890"
                  value={draft.exact_amount}
                  disabled={controlsLocked}
                  onChange={(e) =>
                    setDraft((prev) => ({
                      ...prev,
                      exact_amount: e.target.value,
                    }))
                  }
                />
              </label>
            ) : (
              <>
                <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
                  <span>金额下限</span>
                  <Input
                    inputMode="decimal"
                    placeholder="含边界"
                    value={draft.min_amount}
                    disabled={controlsLocked}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        min_amount: e.target.value,
                      }))
                    }
                  />
                </label>
                <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
                  <span>金额上限</span>
                  <Input
                    inputMode="decimal"
                    placeholder="含边界"
                    value={draft.max_amount}
                    disabled={controlsLocked}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        max_amount: e.target.value,
                      }))
                    }
                  />
                </label>
              </>
            )}
          </div>

          <fieldset className="flex flex-wrap items-center gap-x-5 gap-y-2 rounded-lg border border-line-subtle bg-input/60 px-3.5 py-2.5">
            <legend className="px-1 text-xs font-medium text-ink-secondary">
              交易类型
            </legend>
            {ALL_TRANSACTION_TYPES.map((kind) => {
              const checked = draft.types.includes(kind);
              return (
                <label
                  key={kind}
                  className="inline-flex cursor-pointer items-center gap-2 text-xs text-ink"
                >
                  <input
                    type="checkbox"
                    checked={checked}
                    disabled={controlsLocked}
                    onChange={() => toggleType(kind)}
                    className="size-3.5 accent-accent"
                  />
                  <span>{FINANCE_KIND_LABELS[kind]}</span>
                </label>
              );
            })}
          </fieldset>

          {draftError ? (
            <p role="alert" className="text-xs text-danger">
              {draftError}
            </p>
          ) : null}

          <div className="flex flex-wrap items-center justify-end gap-2">
            <Button
              variant="ghost"
              size="sm"
              disabled={controlsLocked}
              onClick={handleReset}
            >
              重置筛选
            </Button>
            <Button
              type="submit"
              variant="primary"
              size="sm"
              disabled={controlsLocked}
            >
              应用筛选
            </Button>
          </div>
        </form>
      ) : null}

      {chips.length > 0 ? (
        <div
          aria-label="已应用流水筛选"
          className="flex flex-wrap items-center gap-2"
        >
          {chips.map((chip) => (
            <button
              key={chip.key}
              type="button"
              disabled={controlsLocked}
              onClick={chip.remove}
              aria-label={`移除筛选 ${chip.label}`}
              className="inline-flex cursor-pointer items-center gap-1.5 rounded-full border border-accent/30 bg-accent-soft px-2.5 py-1 text-xs font-medium text-[#d4daff] transition-colors hover:border-accent/55 disabled:opacity-45"
            >
              <span>{chip.label}</span>
              <X className="size-3" />
            </button>
          ))}
          <Button
            variant="ghost"
            size="sm"
            disabled={controlsLocked}
            onClick={handleReset}
          >
            清除全部
          </Button>
        </div>
      ) : null}

      {staleSequence ? (
        <StatusBanner
          tone="warning"
          action={
            <Button
              variant="primary"
              size="sm"
              disabled={controlsLocked}
              onClick={onRefreshFirst}
            >
              <RotateCw />
              <span>重刷第一页</span>
            </Button>
          }
        >
          读取期间记账数据已变化，当前页未拼接不同快照。请一键重刷第一页取得完整明细与每日合计。
        </StatusBanner>
      ) : null}

      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-muted">
        <p role="status" className="tabular-nums">
          {data
            ? `第 ${currentPage} / ${totalPages} 页 · 共 ${data.total} 笔`
            : loading
              ? "正在读取流水…"
              : ""}
        </p>
        {data ? (
          <button
            type="button"
            aria-expanded={readingOpen}
            onClick={() => setReadingOpen((prev) => !prev)}
            className="inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-ink-secondary transition-colors hover:bg-surface-hover hover:text-ink"
          >
            <ChevronDown
              className={cn(
                "size-3.5 transition-transform",
                readingOpen && "rotate-180",
              )}
            />
            <span>筛选合计与读取依据</span>
          </button>
        ) : null}
      </div>

      {data && readingOpen ? (
        <section
          aria-label="筛选合计与读取依据"
          className="space-y-3 rounded-xl border border-line-subtle bg-surface/90 p-4 text-xs"
        >
          <p className="leading-relaxed text-ink-secondary tabular-nums">
            记账参考日期 {data.reference.today} · {data.reference.time_zone} ·{" "}
            {readingLabel} · 读取序列号 {data.reference_sequence}
            （不同币种独立统计，绝不跨币种合并计算）。
          </p>
          {data.daily.length === 0 ? (
            <p className="text-ink-muted">此范围没有可汇总的普通收入或支出。</p>
          ) : (
            <ul className="divide-y divide-line-subtle/80 rounded-lg border border-line-subtle bg-input/50">
              {data.daily.map((row) => (
                <li
                  key={row.date}
                  className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 tabular-nums"
                >
                  <time
                    dateTime={row.date}
                    className="font-medium text-ink"
                  >
                    {row.date}
                  </time>
                  <div className="flex flex-wrap items-center gap-2">
                    {row.currencies.map((cur) => (
                      <div
                        key={cur.currency}
                        className="inline-flex flex-wrap items-center gap-1.5 rounded-md border border-line-subtle bg-surface px-2 py-0.5"
                      >
                        <span className="font-semibold text-ink-secondary">
                          {cur.currency}
                        </span>
                        {cur.income ? (
                          <span className="text-success">
                            收入 {formatExactAmount(cur.income.exact)}
                          </span>
                        ) : null}
                        {cur.expense ? (
                          <span className="text-danger">
                            支出 {formatExactAmount(cur.expense.exact)}
                          </span>
                        ) : null}
                      </div>
                    ))}
                  </div>
                </li>
              ))}
            </ul>
          )}
        </section>
      ) : null}

      {loading && !data ? (
        <div className="space-y-3">
          <Skeleton className="h-16 w-full rounded-xl" />
          <Skeleton className="h-16 w-full rounded-xl" />
          <Skeleton className="h-16 w-full rounded-xl" />
        </div>
      ) : error && !data ? (
        <EmptyState
          title={offline ? "当前离线，此范围未缓存" : "流水读取失败"}
          description={error}
          action={
            <Button
              variant="outline"
              size="sm"
              onClick={offline ? onReconnect : onRefreshFirst}
            >
              {offline ? "联网核对会话" : "重新读取"}
            </Button>
          }
        />
      ) : data && data.total === 0 ? (
        <EmptyState
          title={
            filtered
              ? "没有符合当前筛选的账单"
              : endpoints.length === 0
                ? "先建立账户，再记录第一笔收支"
                : "还没有账单"
          }
          description={
            filtered
              ? "尝试放宽日期、类型或金额条件。"
              : "金额严格按八位定点十进制保存与展示。"
          }
          action={
            filtered ? (
              <Button variant="outline" size="sm" onClick={handleReset}>
                清除筛选
              </Button>
            ) : endpoints.length === 0 ? (
              <Button
                variant="primary"
                size="sm"
                disabled={writeLocked || offline}
                onClick={onNewAccount}
              >
                新建账户
              </Button>
            ) : (
              <Button
                variant="primary"
                size="sm"
                disabled={writeLocked || offline}
                onClick={onNewTransaction}
              >
                记一笔
              </Button>
            )
          }
        />
      ) : (
        <div className="space-y-4">
          {grouped.map((group) => (
            <section
              key={group.date}
              className="overflow-hidden rounded-xl border border-line-subtle bg-surface"
            >
              <h3 className="border-b border-line-subtle bg-sidebar/70 px-4 py-2 text-xs font-semibold text-ink-secondary tabular-nums">
                <time dateTime={group.date}>{group.date}</time>
              </h3>
              <ul className="divide-y divide-line-subtle/80">
                {group.rows.map((snapshot) => {
                  const t = snapshot.data;
                  if (!t) return null;
                  const canReuse = t.kind !== "adjustment";
                  return (
                    <li
                      key={snapshot.id}
                      className="flex flex-wrap items-center gap-2 px-3 py-2.5 transition-colors hover:bg-surface-hover sm:px-4"
                    >
                      <button
                        type="button"
                        onClick={() => onOpenDetail(snapshot)}
                        className="flex min-w-0 flex-1 cursor-pointer flex-wrap items-center justify-between gap-3 rounded-lg text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                      >
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="truncate text-[13px] font-medium text-ink">
                              {t.category || FINANCE_KIND_LABELS[t.kind]}
                            </span>
                            <Badge variant={kindBadgeVariant(t.kind)}>
                              {FINANCE_KIND_LABELS[t.kind]}
                            </Badge>
                          </div>
                          <p className="mt-0.5 truncate text-xs text-ink-muted tabular-nums">
                            {[t.minute, t.note].filter(Boolean).join(" · ") ||
                              "无备注"}
                          </p>
                        </div>

                        <div className="flex shrink-0 flex-col items-end gap-0.5 text-right tabular-nums">
                          {t.from ? (
                            <span className="text-[13px] font-semibold text-danger">
                              <bdi>
                                −{formatExactAmount(t.from.amount)}{" "}
                                <span className="text-xs font-normal text-ink-muted">
                                  {endpointMap.get(t.from.endpoint)?.currency ??
                                    ""}
                                </span>
                              </bdi>
                              <span className="ml-1.5 text-[11px] font-normal text-ink-muted">
                                {endpointMap.get(t.from.endpoint)?.account.data
                                  ?.name ?? t.from.endpoint}
                              </span>
                            </span>
                          ) : null}
                          {t.to ? (
                            <span className="text-[13px] font-semibold text-success">
                              <bdi>
                                +{formatExactAmount(t.to.amount)}{" "}
                                <span className="text-xs font-normal text-ink-muted">
                                  {endpointMap.get(t.to.endpoint)?.currency ??
                                    ""}
                                </span>
                              </bdi>
                              <span className="ml-1.5 text-[11px] font-normal text-ink-muted">
                                {endpointMap.get(t.to.endpoint)?.account.data
                                  ?.name ?? t.to.endpoint}
                              </span>
                            </span>
                          ) : null}
                        </div>
                      </button>

                      {canReuse ? (
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={writeLocked || offline}
                          onClick={() => onReuseTransaction(snapshot)}
                          title="再记一笔（清空金额与备注）"
                          className="shrink-0 text-ink-secondary hover:text-ink"
                        >
                          <CopyPlus />
                          <span className="hidden sm:inline">再记一笔</span>
                        </Button>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            </section>
          ))}
        </div>
      )}

      {data && (offset > 0 || data.has_more) ? (
        <div className="flex items-center justify-between gap-2 pt-1">
          <Button
            variant="outline"
            size="sm"
            disabled={controlsLocked || offset === 0}
            onClick={() => onPage(-25)}
          >
            <ChevronLeft />
            <span>上一页</span>
          </Button>
          <span className="text-xs text-ink-muted tabular-nums">
            第 {currentPage} / {totalPages} 页
          </span>
          <Button
            variant="outline"
            size="sm"
            disabled={controlsLocked || !data.has_more}
            onClick={() => onPage(25)}
          >
            <span>下一页</span>
            <ChevronRight />
          </Button>
        </div>
      ) : null}
    </div>
  );
}
