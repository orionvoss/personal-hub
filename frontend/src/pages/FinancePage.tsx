import {
  History,
  PieChart,
  Repeat,
  Wallet,
} from "lucide-react";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useRouter } from "@/app/router";
import { Badge } from "@/components/ui/badge";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useHub } from "@/core/hub-context";
import { useModuleRuntime } from "@/core/module-runtime";
import { localTimestamp } from "@/core/preferences";
import type { HubError, SyncChange, SyncSession } from "@/core/types";
import {
  AccountEditorDialog,
  type EditingAccountTarget,
} from "@/modules/finance/AccountEditorDialog";
import { AccountsTab } from "@/modules/finance/AccountsTab";
import {
  BalanceAdjustDialog,
  type AdjustBalanceState,
  type EditingAdjustTarget,
} from "@/modules/finance/BalanceAdjustDialog";
import { BillPeriodDialog } from "@/modules/finance/BillPeriodDialog";
import {
  BillPlanEditorDialog,
  type EditingBillPlanTarget,
} from "@/modules/finance/BillPlanEditorDialog";
import { BillsTab } from "@/modules/finance/BillsTab";
import {
  BudgetEditorDialog,
  type EditingBudgetTarget,
} from "@/modules/finance/BudgetEditorDialog";
import { BudgetsTab } from "@/modules/finance/BudgetsTab";
import {
  readRememberedFinanceTab,
  rememberEntryPreference,
  writeRememberedFinanceTab,
} from "@/modules/finance/entry-defaults";
import { FinanceReferenceDialog } from "@/modules/finance/FinanceReferenceDialog";
import { HistoryTab } from "@/modules/finance/HistoryTab";
import {
  TransactionDetailDialog,
} from "@/modules/finance/TransactionDetailDialog";
import {
  TransactionEditorDialog,
  type EditingTransactionTarget,
} from "@/modules/finance/TransactionEditorDialog";
import {
  ALL_TRANSACTION_TYPES,
  DEFAULT_BILL_PERIOD_FILTER,
  DEFAULT_HISTORY_FILTER,
  type BillPeriodCursor,
  type BillPeriodDetailResponse,
  type BillPeriodFilterState,
  type BillPeriodProjection,
  type BillPeriodsResponse,
  type BillPlansResponse,
  type ExactAmount,
  type FinanceAccountData,
  type FinanceAccountSnapshot,
  type FinanceBillPlanSnapshot,
  type FinanceBudgetData,
  type FinanceCategoriesResponse,
  type FinanceCurrencyCode,
  type FinanceAccountsResponse,
  type FinanceEntryResponse,
  type FinanceMonthCurrencySummary,
  type FinanceMonthResponse,
  type FinanceMutationBody,
  type FinanceOperation,
  type FinanceReference,
  type FinanceSnapshot,
  type FinanceTabKey,
  type FinanceTransactionData,
  type FinanceTransactionSnapshot,
  type FinanceTransactionsResponse,
  type HistoryFilterState,
} from "@/modules/finance/types";
import {
  financeFailure,
  financeOffline,
  financeReadMessage,
  financeSync,
  flattenEndpoints,
  historyDirectory,
  validateFinance,
  validateSafeSequence,
  validFinanceId,
  validFinanceReceipt,
} from "@/modules/finance/validation";
import { WriteRecoveryBanner } from "@/modules/finance/WriteRecoveryBanner";

interface PeriodAppliedCursor {
  filter: BillPeriodFilterState;
  pages: (BillPeriodCursor | null)[];
  sequence: number;
  today: string;
}

interface RefDialogState {
  open: boolean;
  id: string | null;
  loading: boolean;
  snapshot: FinanceSnapshot | null;
  balances?: Record<string, ExactAmount | null>;
  error: string | null;
}

function buildTransactionQuery(
  filter: HistoryFilterState,
  offset: number,
  atSequence: number | null,
): string {
  const params = new URLSearchParams({ limit: "25", offset: String(offset) });
  if (filter.start_date) params.set("start_date", filter.start_date);
  if (filter.end_date) params.set("end_date", filter.end_date);
  if (filter.account) params.set("account", filter.account);
  if (filter.category !== null) params.set("category", filter.category);
  if (filter.note) params.set("note", filter.note);
  if (filter.amount_mode === "exact" && filter.exact_amount) {
    params.set("currency", filter.currency);
    params.set("exact_amount", filter.exact_amount);
  } else if (filter.min_amount || filter.max_amount) {
    params.set("currency", filter.currency);
    if (filter.min_amount) params.set("min_amount", filter.min_amount);
    if (filter.max_amount) params.set("max_amount", filter.max_amount);
  }
  const types =
    filter.types.length === 0 ? "none" : filter.types.join(",");
  params.set("types", types);
  if (atSequence !== null) params.set("at_sequence", String(atSequence));
  return `/finance/transactions?${params}`;
}

function collectPlansFromSession(own: SyncSession | null): FinanceBillPlanSnapshot[] {
  if (!own) return [];
  const plans: FinanceBillPlanSnapshot[] = [];
  for (const snapshot of own.state.values()) {
    if (snapshot.kind === "bill_plan") {
      plans.push(snapshot as unknown as FinanceBillPlanSnapshot);
    }
  }
  return plans;
}

export function FinancePage() {
  const { search, locationKey, navigate } = useRouter();
  const { displayZone, notify } = useHub();

  const [activeTab, setActiveTab] = useState<FinanceTabKey>(() =>
    readRememberedFinanceTab(),
  );
  const [reference, setReference] = useState<FinanceReference | null>(null);

  // Directory & accounts
  const [accounts, setAccounts] = useState<FinanceAccountSnapshot[]>([]);
  const [balances, setBalances] = useState<Record<string, ExactAmount | null>>({});
  const [categories, setCategories] = useState<string[]>([]);
  const [accountsCacheLabel, setAccountsCacheLabel] = useState("");
  const [accountsLoading, setAccountsLoading] = useState(false);
  const [accountsError, setAccountsError] = useState<string | null>(null);

  // History
  const [historyFilter, setHistoryFilter] = useState<HistoryFilterState>(() => ({
    ...DEFAULT_HISTORY_FILTER,
    types: [...ALL_TRANSACTION_TYPES],
  }));
  const [historyData, setHistoryData] =
    useState<FinanceTransactionsResponse | null>(null);
  const [historyOffset, setHistoryOffset] = useState(0);
  const [historySeq, setHistorySeq] = useState<number | null>(null);
  const [historyLoading, setHistoryLoading] = useState(false);
  const [historyError, setHistoryError] = useState<string | null>(null);
  const [historyStale, setHistoryStale] = useState(false);
  const [historyReadingLabel, setHistoryReadingLabel] = useState("");

  // Bills - Periods
  const [periodFilter, setPeriodFilter] = useState<BillPeriodFilterState>({
    ...DEFAULT_BILL_PERIOD_FILTER,
  });
  const [periodsData, setPeriodsData] = useState<BillPeriodsResponse | null>(null);
  const [periodApplied, setPeriodApplied] =
    useState<PeriodAppliedCursor | null>(null);
  const [periodReturnTo, setPeriodReturnTo] =
    useState<PeriodAppliedCursor | null>(null);
  const [periodsLoading, setPeriodsLoading] = useState(false);
  const [periodsError, setPeriodsError] = useState<string | null>(null);
  const [periodsStale, setPeriodsStale] = useState(false);

  // Bills - Plans
  const [plansData, setPlansData] = useState<BillPlansResponse | null>(null);
  const [plansIncludeDeleted, setPlansIncludeDeleted] = useState(false);
  const [plansCursors, setPlansCursors] = useState<string[]>([""]);
  const [plansLoading, setPlansLoading] = useState(false);
  const [plansError, setPlansError] = useState<string | null>(null);
  const [plansStale, setPlansStale] = useState(false);
  const [knownPlans, setKnownPlans] = useState<FinanceBillPlanSnapshot[]>([]);

  // Budgets & Month summary
  const [selectedMonth, setSelectedMonth] = useState("");
  const [monthData, setMonthData] = useState<FinanceMonthResponse | null>(null);
  const [monthCacheLabel, setMonthCacheLabel] = useState("");
  const [monthLoading, setMonthLoading] = useState(false);
  const [monthError, setMonthError] = useState<string | null>(null);

  // Dialog states
  const [detailTx, setDetailTx] = useState<FinanceTransactionSnapshot | null>(
    null,
  );
  const [txEditor, setTxEditor] = useState<{
    target: EditingTransactionTarget;
    key: number;
  } | null>(null);
  const [accountEditor, setAccountEditor] = useState<{
    target: EditingAccountTarget;
    key: number;
  } | null>(null);
  const [adjustEditor, setAdjustEditor] = useState<{
    target: EditingAdjustTarget;
    key: number;
  } | null>(null);
  const [adjustSwitching, setAdjustSwitching] = useState(false);
  const [budgetEditor, setBudgetEditor] = useState<{
    target: EditingBudgetTarget;
    key: number;
  } | null>(null);
  const [billPlanEditor, setBillPlanEditor] = useState<{
    target: EditingBillPlanTarget;
    key: number;
  } | null>(null);
  const [billPeriodTarget, setBillPeriodTarget] = useState<{
    period: BillPeriodProjection;
    key: number;
  } | null>(null);
  const [refDialog, setRefDialog] = useState<RefDialogState>({
    open: false,
    id: null,
    loading: false,
    snapshot: null,
    error: null,
  });
  const [editorError, setEditorError] = useState<string | null>(null);

  // Mutable refs for async handlers & exact cache invalidation
  const activeTabRef = useRef<FinanceTabKey>(activeTab);
  const loadedViewsRef = useRef<Set<FinanceTabKey>>(new Set());
  const accountsReadyRef = useRef(false);
  const accountsSeqRef = useRef<number | null>(null);
  const categoriesReadyRef = useRef(false);
  const referenceRef = useRef<FinanceReference | null>(null);
  const accountsRef = useRef<FinanceAccountSnapshot[]>([]);
  const historyFilterRef = useRef<HistoryFilterState>(historyFilter);
  const historyOffsetRef = useRef(historyOffset);
  const historySeqRef = useRef<number | null>(historySeq);
  const periodAppliedRef = useRef<PeriodAppliedCursor | null>(periodApplied);
  const periodReturnToRef = useRef<PeriodAppliedCursor | null>(periodReturnTo);
  const periodsDataRef = useRef<BillPeriodsResponse | null>(periodsData);
  const plansDataRef = useRef<BillPlansResponse | null>(plansData);
  const plansCursorsRef = useRef<string[]>(plansCursors);
  const plansIncludeDeletedRef = useRef(plansIncludeDeleted);
  const selectedMonthRef = useRef(selectedMonth);
  const dialogKeyRef = useRef(0);
  const createIntentRef = useRef(false);
  const prevZoneRef = useRef(displayZone);
  const activeEditorRef = useRef<
    "tx" | "account" | "adjust" | "budget" | "bill" | "bill-period" | null
  >(null);
  const editorEntityIdRef = useRef<string | null>(null);
  const editorBaseVersionRef = useRef<number>(0);

  useEffect(() => {
    activeTabRef.current = activeTab;
    referenceRef.current = reference;
    accountsRef.current = accounts;
    historyFilterRef.current = historyFilter;
    historyOffsetRef.current = historyOffset;
    historySeqRef.current = historySeq;
    periodAppliedRef.current = periodApplied;
    periodReturnToRef.current = periodReturnTo;
    periodsDataRef.current = periodsData;
    plansDataRef.current = plansData;
    plansCursorsRef.current = plansCursors;
    plansIncludeDeletedRef.current = plansIncludeDeleted;
    selectedMonthRef.current = selectedMonth;
  });

  const endpoints = useMemo(() => flattenEndpoints(accounts), [accounts]);

  const invalidateAll = useCallback(() => {
    loadedViewsRef.current.clear();
    accountsReadyRef.current = false;
    categoriesReadyRef.current = false;
  }, []);

  const cacheLabel = useCallback(
    (own: SyncSession | null, what: string) => {
      if (own?.offline) {
        return `${what} · 离线缓存截至 ${
          own.cacheAsOf ? localTimestamp(own.cacheAsOf) : "未知时间"
        }；未缓存的范围不可用`;
      }
      return `${what} · 本次服务器读取 ${localTimestamp(Date.now())}`;
    },
    [],
  );

  const closeAllEditors = useCallback(() => {
    setTxEditor(null);
    setAccountEditor(null);
    setAdjustEditor(null);
    setBudgetEditor(null);
    setBillPlanEditor(null);
    setBillPeriodTarget(null);
    setEditorError(null);
    activeEditorRef.current = null;
    editorEntityIdRef.current = null;
    editorBaseVersionRef.current = 0;
  }, []);

  const loadTabRef = useRef<
    (
      tab: FinanceTabKey,
      options?: { strict?: boolean; own?: SyncSession },
    ) => Promise<void>
  >(async () => {});

  const { runtime, state: moduleState } = useModuleRuntime({
    area: "finance",
    scope: "finance",
    schema: financeSync,
    offlinePolicy: financeOffline,
    failure: financeFailure,
    onlineStatusMessage: "已接入记账工作台。",
    offlineStatusMessage:
      "离线副本 · 仅可浏览已缓存视图与本机快照，动账操作已禁用。",
    pendingStatusMessage: "上次记账请求结果未知，请原样重试。",
    signedOutMessage: "已退出登录，记账内容已隐藏。",
    pendingWrites: {
      validReceipt: validFinanceReceipt,
      onReceipt(result, item) {
        invalidateAll();
        const op = (item.body.operation as { type?: string } | undefined)?.type;
        const snap = result.finance as FinanceSnapshot | null | undefined;
        if (op === "put" && snap?.kind === "transaction" && !snap.deleted && snap.data) {
          const allEps = flattenEndpoints(accountsRef.current);
          rememberEntryPreference(item.own.generation, snap.data, (id) =>
            allEps.find((e) => e.id === id),
          );
        }
      },
      async refreshAfterWrite(own) {
        await loadTabRef.current(activeTabRef.current, { strict: true, own });
      },
      onSettled(result) {
        const unchanged = result.unchanged === true;
        const snap = result.finance as FinanceSnapshot | null | undefined;
        closeAllEditors();
        if (unchanged) {
          const msg = "未产生变动（服务端返回未改动回执，无新序列号）。";
          notify("info", "已核对，无变更", msg);
          runtime.setStatus(msg, false);
        } else if (snap?.deleted) {
          notify("success", "已永久删除", "记录已删除，对应贡献已撤销。");
        } else {
          notify("success", "已保存并确认", "服务端回执与视图均已更新。");
        }
      },
      rejected(error, _item, setStatus) {
        setEditorError(error.message);
        setStatus(error.message, true);
        notify("error", "操作被拒绝", error.message);
      },
      show(error, item, setStatus) {
        if (item?.result) {
          const msg = `已保存到服务器。本机回执记录更新失败：${error.message}`;
          setEditorError(msg);
          setStatus(msg, true);
          notify("warning", "已保存，等待更新本机状态", msg);
        } else {
          setEditorError(error.message);
          setStatus(error.message, true);
          notify("error", "记账请求状态", error.message);
        }
      },
    },
    onSnapshotsChanged(own) {
      setKnownPlans(collectPlansFromSession(own));
    },
    onChangesApplied(changes: SyncChange[], own: SyncSession) {
      setKnownPlans(collectPlansFromSession(own));
      let invalidatedActive = false;
      for (const change of changes) {
        if (change.entity_type !== "finance") continue;
        const fin = change.finance as { kind?: string } | undefined;
        switch (fin?.kind) {
          case "transaction":
            invalidateAll();
            invalidatedActive = true;
            break;
          case "account":
            accountsReadyRef.current = false;
            loadedViewsRef.current.delete("accounts");
            loadedViewsRef.current.delete("history");
            loadedViewsRef.current.delete("bills");
            if (
              activeTabRef.current === "accounts" ||
              activeTabRef.current === "history" ||
              activeTabRef.current === "bills"
            ) {
              invalidatedActive = true;
            }
            break;
          case "budget":
            loadedViewsRef.current.delete("month");
            if (activeTabRef.current === "month") invalidatedActive = true;
            break;
          case "bill_plan":
          case "bill_period":
            loadedViewsRef.current.delete("bills");
            if (activeTabRef.current === "bills") invalidatedActive = true;
            break;
        }
      }
      if (
        invalidatedActive &&
        !runtime.io.busy &&
        !runtime.io.accessing &&
        !runtime.io.preparing &&
        !runtime.io.pending &&
        !runtime.io.completion &&
        !own.offline
      ) {
        void loadTabRef.current(activeTabRef.current, { own });
      }
    },
    async onActivated(own) {
      setKnownPlans(collectPlansFromSession(own));
      invalidateAll();
      await loadTabRef.current(activeTabRef.current, { own });
    },
    async onRefreshed(own) {
      setKnownPlans(collectPlansFromSession(own));
      invalidateAll();
      await loadTabRef.current(activeTabRef.current, { own });
    },
    onDisconnected() {
      invalidateAll();
      accountsSeqRef.current = null;
      referenceRef.current = null;
      setReference(null);
      setAccounts([]);
      setBalances({});
      setCategories([]);
      setHistoryData(null);
      setHistoryOffset(0);
      setHistorySeq(null);
      setHistoryError(null);
      setHistoryStale(false);
      setPeriodsData(null);
      setPeriodApplied(null);
      setPeriodReturnTo(null);
      setPeriodsError(null);
      setPeriodsStale(false);
      setPlansData(null);
      setPlansCursors([""]);
      setPlansError(null);
      setPlansStale(false);
      setKnownPlans([]);
      setMonthData(null);
      setMonthError(null);
      setDetailTx(null);
      closeAllEditors();
    },
  });

  const io = runtime.io;

  const updateReference = useCallback((next: FinanceReference | undefined) => {
    if (!next) return;
    referenceRef.current = next;
    setReference(next);
  }, []);

  const loadAccounts = useCallback(
    async ({
      own = io.session,
      directoryOnly = false,
    }: { own?: SyncSession | null; directoryOnly?: boolean } = {}) => {
      if (!own) return;
      if (!directoryOnly) {
        setAccountsLoading(true);
        setAccountsError(null);
      }
      try {
        const nextAccounts: FinanceAccountSnapshot[] = [];
        const nextBalances: Record<string, ExactAmount | null> = {};
        let after = "";
        let sequence: number | null = null;
        let nextRef: FinanceReference | undefined;
        let hasMore = false;
        do {
          const url =
            `/finance/accounts?limit=100&after=${encodeURIComponent(after)}` +
            (directoryOnly ? "&directory_only=true" : "");
          const r = await io.api<FinanceAccountsResponse>(url, "GET", undefined, own);
          if (own !== io.session) return;
          const seq = validateSafeSequence(r.reference_sequence);
          if (sequence !== null && sequence !== seq) {
            throw financeFailure("finance_refresh_required");
          }
          sequence = seq;
          nextRef = r.reference;
          nextAccounts.push(...r.accounts);
          if (r.balances) Object.assign(nextBalances, r.balances);
          after = r.next_after ?? "";
          hasMore = r.has_more;
          if (nextAccounts.length > 10_000) {
            throw new Error("账户超过页面一万项上限。");
          }
        } while (hasMore);
        if (own !== io.session) return;
        setAccounts(nextAccounts);
        accountsRef.current = nextAccounts;
        accountsSeqRef.current = sequence;
        accountsReadyRef.current = true;
        if (nextRef) updateReference(nextRef);
        if (!directoryOnly) {
          setBalances(nextBalances);
          setAccountsCacheLabel(cacheLabel(own, "余额与账户"));
        }
      } catch (error) {
        if (!directoryOnly && own === io.session) {
          setAccountsError(financeReadMessage(error));
        }
        throw error;
      } finally {
        if (!directoryOnly && own === io.session) {
          setAccountsLoading(false);
        }
      }
    },
    [io, cacheLabel, updateReference],
  );

  const loadCategories = useCallback(
    async (own: SyncSession | null = io.session) => {
      if (!own) return;
      const r = await io.api<FinanceCategoriesResponse>(
        "/finance/categories",
        "GET",
        undefined,
        own,
      );
      if (own !== io.session) return;
      setCategories(r.categories);
      categoriesReadyRef.current = true;
    },
    [io],
  );

  const loadHistory = useCallback(
    async ({
      own = io.session,
      filter = historyFilterRef.current,
      offset = 0,
      atSequence = null,
      allowRetry = true,
    }: {
      own?: SyncSession | null;
      filter?: HistoryFilterState;
      offset?: number;
      atSequence?: number | null;
      allowRetry?: boolean;
    } = {}) => {
      if (!own) return;
      setHistoryLoading(true);
      setHistoryError(null);
      try {
        let reqOffset = offset;
        let reqSeq = atSequence;
        let retried = false;
        let r: FinanceTransactionsResponse;
        let seq: number;
        while (true) {
          const url = buildTransactionQuery(
            filter,
            reqSeq === null ? 0 : reqOffset,
            reqSeq,
          );
          r = await io.api<FinanceTransactionsResponse>(
            url,
            "GET",
            undefined,
            own,
          );
          if (own !== io.session) return;
          seq = validateSafeSequence(r.reference_sequence);
          if (reqOffset > 0 && (reqSeq === null || !r.transactions.length)) {
            const lastOffset = Math.max(0, Math.ceil(r.total / 25) - 1) * 25;
            if (!retried && allowRetry && (lastOffset > 0 || r.total > 0)) {
              retried = true;
              reqOffset = Math.min(reqOffset, lastOffset);
              reqSeq = seq;
              continue;
            }
            reqOffset = 0;
          }
          break;
        }
        if (accountsSeqRef.current !== seq || !categoriesReadyRef.current) {
          const localDir = historyDirectory(own, seq);
          if (localDir) {
            setAccounts(localDir.accounts);
            accountsRef.current = localDir.accounts;
            accountsSeqRef.current = seq;
            setCategories(localDir.categories);
            categoriesReadyRef.current = true;
          } else {
            await Promise.all([
              loadAccounts({ own, directoryOnly: true }),
              loadCategories(own),
            ]);
          }
        }
        if (own !== io.session) return;
        setHistoryFilter(filter);
        historyFilterRef.current = filter;
        setHistoryOffset(reqOffset);
        historyOffsetRef.current = reqOffset;
        setHistorySeq(seq);
        historySeqRef.current = seq;
        setHistoryData(r);
        setHistoryStale(false);
        setHistoryReadingLabel(cacheLabel(own, "每日合计"));
        updateReference(r.reference);
      } catch (error) {
        if (own !== io.session) return;
        const code = (error as Partial<HubError> | null)?.code;
        if (code === "finance_refresh_required" && atSequence !== null) {
          setHistoryStale(true);
          runtime.setStatus("读取期间数据已变化，请重刷第一页。", true);
          return;
        }
        setHistoryError(financeReadMessage(error));
        throw error;
      } finally {
        if (own === io.session) setHistoryLoading(false);
      }
    },
    [io, cacheLabel, loadAccounts, loadCategories, updateReference, runtime],
  );

  const loadBillPeriods = useCallback(
    async ({
      own = io.session,
      filter = periodAppliedRef.current?.filter ?? DEFAULT_BILL_PERIOD_FILTER,
      direction = 0,
      source = periodReturnToRef.current,
      resume,
    }: {
      own?: SyncSession | null;
      filter?: BillPeriodFilterState;
      direction?: -1 | 0 | 1;
      source?: PeriodAppliedCursor | null;
      resume?: PeriodAppliedCursor | null;
    } = {}) => {
      if (!own) return;
      setPeriodsLoading(true);
      setPeriodsError(null);
      try {
        const applied = periodAppliedRef.current;
        const current = periodsDataRef.current;
        let pages =
          direction > 0 && applied && current?.next
            ? [...applied.pages, current.next]
            : direction < 0 && applied
              ? applied.pages.slice(0, -1)
              : (resume?.pages ?? [null]);
        const basis = direction !== 0 ? applied : (resume ?? null);
        const params = new URLSearchParams({
          status: filter.status,
          limit: "25",
        });
        if (filter.plan_id) params.set("plan_id", filter.plan_id);
        if (filter.start_date) params.set("start_date", filter.start_date);
        if (filter.end_date) params.set("end_date", filter.end_date);
        if (basis) {
          const cursor = pages.at(-1);
          if (cursor) {
            params.set("after_date", cursor.after_date);
            params.set("after_id", cursor.after_id);
          }
          params.set("at_sequence", String(basis.sequence));
          params.set("at_today", basis.today);
        }
        const readPage = () => io.api<BillPeriodsResponse>(
          `/finance/bill-periods?${params}`,
          "GET",
          undefined,
          own,
        );
        let r: BillPeriodsResponse;
        try {
          r = await readPage();
        } catch (error) {
          if (!resume || (error as HubError).code !== "finance_refresh_required") throw error;
          if (own !== io.session) return;
          setPeriodReturnTo(null);
          periodReturnToRef.current = null;
          pages = [null];
          for (const key of ["after_date", "after_id", "at_sequence", "at_today"]) {
            params.delete(key);
          }
          r = await readPage();
        }
        if (own !== io.session) return;
        const seq = validateSafeSequence(r.reference_sequence);
        setPeriodsData(r);
        periodsDataRef.current = r;
        setPeriodFilter(filter);
        const nextApplied: PeriodAppliedCursor = {
          filter,
          pages,
          sequence: seq,
          today: r.reference.today,
        };
        setPeriodApplied(nextApplied);
        periodAppliedRef.current = nextApplied;
        setPeriodReturnTo(source);
        periodReturnToRef.current = source;
        setPeriodsStale(false);
        updateReference(r.reference);
      } catch (error) {
        if (own !== io.session) return;
        const code = (error as Partial<HubError> | null)?.code;
        if (code === "finance_refresh_required" && direction !== 0) {
          setPeriodsStale(true);
          runtime.setStatus("账期查询期间数据已变化，请重刷第一页。", true);
          return;
        }
        setPeriodsError(financeReadMessage(error));
        throw error;
      } finally {
        if (own === io.session) setPeriodsLoading(false);
      }
    },
    [io, updateReference, runtime],
  );

  const loadBillPlans = useCallback(
    async ({
      own = io.session,
      includeDeleted = plansIncludeDeletedRef.current,
      direction = 0,
    }: {
      own?: SyncSession | null;
      includeDeleted?: boolean;
      direction?: -1 | 0 | 1;
    } = {}) => {
      if (!own) return;
      setPlansLoading(true);
      setPlansError(null);
      try {
        const cursors = plansCursorsRef.current;
        const current = plansDataRef.current;
        const pages =
          direction > 0 && current?.next_after
            ? [...cursors, current.next_after]
            : direction < 0
              ? cursors.slice(0, -1)
              : [""];
        const params = new URLSearchParams({
          limit: "25",
          include_deleted: String(includeDeleted),
          after: pages.at(-1) ?? "",
        });
        if (direction !== 0 && current) {
          params.set("at_sequence", String(current.reference_sequence));
        }
        const r = await io.api<BillPlansResponse>(
          `/finance/bills?${params}`,
          "GET",
          undefined,
          own,
        );
        if (own !== io.session) return;
        setPlansData(r);
        plansDataRef.current = r;
        setPlansCursors(pages);
        plansCursorsRef.current = pages;
        setPlansIncludeDeleted(includeDeleted);
        plansIncludeDeletedRef.current = includeDeleted;
        setPlansStale(false);
        updateReference(r.reference);
      } catch (error) {
        if (own !== io.session) return;
        const code = (error as Partial<HubError> | null)?.code;
        if (code === "finance_refresh_required" && direction !== 0) {
          setPlansStale(true);
          runtime.setStatus("计划查询期间数据已变化，请重刷第一页。", true);
          return;
        }
        setPlansError(financeReadMessage(error));
        throw error;
      } finally {
        if (own === io.session) setPlansLoading(false);
      }
    },
    [io, updateReference, runtime],
  );

  const loadMonth = useCallback(
    async ({
      own = io.session,
      month,
    }: { own?: SyncSession | null; month?: string } = {}) => {
      if (!own) return;
      setMonthLoading(true);
      setMonthError(null);
      try {
        let targetMonth = month ?? selectedMonthRef.current;
        if (!targetMonth) {
          if (!referenceRef.current) {
            await loadAccounts({ own, directoryOnly: true });
          }
          targetMonth = referenceRef.current?.today.slice(0, 7) ?? "";
        }
        if (!targetMonth) {
          throw new Error("请先联网读取记账参考日期。");
        }
        setSelectedMonth(targetMonth);
        selectedMonthRef.current = targetMonth;
        const r = await io.api<FinanceMonthResponse>(
          `/finance/month?month=${encodeURIComponent(targetMonth)}`,
          "GET",
          undefined,
          own,
        );
        if (own !== io.session || selectedMonthRef.current !== targetMonth) return;
        setMonthData(r);
        setMonthCacheLabel(cacheLabel(own, `${r.month} 汇总与预算`));
        updateReference(r.reference);
      } catch (error) {
        if (own === io.session) {
          setMonthError(financeReadMessage(error));
        }
        throw error;
      } finally {
        if (own === io.session) setMonthLoading(false);
      }
    },
    [io, cacheLabel, loadAccounts, updateReference],
  );

  const loadTab = useCallback(
    async (
      tab: FinanceTabKey,
      {
        strict = false,
        own = io.session ?? undefined,
      }: { strict?: boolean; own?: SyncSession } = {},
    ) => {
      if (!own) return;
      const runStrict = async (action: () => Promise<void>) => {
        await action();
        if (strict && own.offline) {
          throw new Error("网络连接中断，当前只有本机缓存。");
        }
      };
      if (tab === "history") {
        await runStrict(() =>
          loadHistory({
            own,
            filter: historyFilterRef.current,
            offset: historyOffsetRef.current,
            // Discover the current sequence before restoring a later offset.
            atSequence: null,
          }),
        );
      } else if (tab === "accounts") {
        await runStrict(() => loadAccounts({ own, directoryOnly: false }));
      } else if (tab === "bills") {
        const deps: Promise<unknown>[] = [];
        if (!accountsReadyRef.current) {
          deps.push(loadAccounts({ own, directoryOnly: true }));
        }
        if (!categoriesReadyRef.current) {
          deps.push(loadCategories(own));
        }
        await Promise.all(deps);
        await Promise.all([
          runStrict(() => loadBillPlans({ own })),
          runStrict(() => loadBillPeriods({ own })),
        ]);
      } else if (tab === "month") {
        await runStrict(() => loadMonth({ own }));
      }
      if (own === io.session && !own.offline) {
        loadedViewsRef.current.add(tab);
      }
    },
    [io, loadHistory, loadAccounts, loadCategories, loadBillPlans, loadBillPeriods, loadMonth],
  );

  useEffect(() => {
    loadTabRef.current = loadTab;
  }, [loadTab]);

  // Time zone change invalidates finance reference & caches; active current-month budget follows new reference month.
  useEffect(() => {
    if (prevZoneRef.current === displayZone) return;
    prevZoneRef.current = displayZone;
    const oldRefMonth = referenceRef.current?.today.slice(0, 7);
    invalidateAll();
    if (oldRefMonth && selectedMonthRef.current === oldRefMonth) {
      selectedMonthRef.current = "";
      queueMicrotask(() => {
        if (selectedMonthRef.current === "") setSelectedMonth("");
      });
    }
    referenceRef.current = null;
    queueMicrotask(() => {
      if (referenceRef.current === null) setReference(null);
    });
    const own = io.session;
    if (
      own &&
      !own.offline &&
      !io.busy &&
      !io.accessing &&
      !io.pending &&
      !io.completion
    ) {
      void loadTab(activeTabRef.current, { own }).catch((error) => {
        runtime.setStatus(financeReadMessage(error), true);
      });
    }
  }, [displayZone, invalidateAll, io, loadTab, runtime]);

  // Parse deep links: ?create=transaction or ?open=entry&id=...
  useEffect(() => {
    if (!search) return;
    const params = new URLSearchParams(search);
    const hasOpen = params.has("open");
    const hasCreate = params.has("create");
    if (!hasOpen && !hasCreate) return;

    if (hasCreate && !hasOpen) {
      const valid =
        params.get("create") === "transaction" &&
        params.getAll("create").length === 1;
      params.delete("create");
      const qs = params.toString();
      navigate(`/finance${qs ? `?${qs}` : ""}`, { replace: true });
      if (valid) {
        if (!navigator.onLine || io.session?.offline) {
          notify("warning", "暂时无法新建交易", "请联网后重新发起新建。");
          return;
        }
        if (activeTabRef.current !== "history") loadedViewsRef.current.delete("history");
        createIntentRef.current = true;
        activeTabRef.current = "history";
        queueMicrotask(() => {
          setActiveTab("history");
          writeRememberedFinanceTab("history");
        });
      } else {
        notify("warning", "入口参数无效", "请从记账页发起新建交易。");
      }
      return;
    }

    if (hasOpen) {
      const openType = params.get("open");
      const openId = params.get("id");
      const valid =
        openType === "entry" &&
        params.getAll("open").length === 1 &&
        params.getAll("id").length === 1 &&
        validFinanceId(openId);
      if (!valid) {
        params.delete("open");
        params.delete("id");
        params.delete("create");
        const qs = params.toString();
        navigate(`/finance${qs ? `?${qs}` : ""}`, { replace: true });
        notify("warning", "关联入口无效", "关联的记账对象身份无效。");
        return;
      }
      queueMicrotask(() => {
        setRefDialog({
          open: true,
          id: openId,
          loading: true,
          snapshot: null,
          error: null,
        });
      });
    }
  }, [search, locationKey, navigate, notify, io]);

  // Load read-only deep link object once session is ready.
  useEffect(() => {
    if (!refDialog.open || !refDialog.id || !moduleState.session) return;
    const own = moduleState.session;
    const targetId = refDialog.id;
    let cancelled = false;
    void (async () => {
      try {
        const result = own.offline
          ? {
              finance: own.state.get(`finance:${targetId}`) as unknown as
                | FinanceSnapshot
                | undefined,
              balances: undefined,
            }
          : await io.api<FinanceEntryResponse>(
              `/finance/entries/${encodeURIComponent(targetId)}`,
              "GET",
              undefined,
              own,
            );
        if (cancelled || own !== io.session) return;
        const snapshot = result.finance;
        if (!snapshot || snapshot.deleted || snapshot.id !== targetId) {
          throw new Error("这项记账对象已删除，或未在本机缓存。");
        }
        validateFinance(snapshot);
        if (
          ["transaction", "bill_plan", "bill_period"].includes(snapshot.kind) &&
          accountsRef.current.length === 0 &&
          !own.offline
        ) {
          await loadAccounts({ own, directoryOnly: true });
        }
        if (cancelled || own !== io.session) return;
        setRefDialog({
          open: true,
          id: targetId,
          loading: false,
          snapshot,
          balances: result.balances,
          error: null,
        });
      } catch (error) {
        if (cancelled || own !== io.session) return;
        setRefDialog({
          open: true,
          id: targetId,
          loading: false,
          snapshot: null,
          error: financeReadMessage(error),
        });
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [refDialog.open, refDialog.id, moduleState.session, io, loadAccounts]);

  const closeReferenceDialog = () => {
    setRefDialog({
      open: false,
      id: null,
      loading: false,
      snapshot: null,
      error: null,
    });
    const params = new URLSearchParams(search);
    if (params.has("open") || params.has("id")) {
      params.delete("open");
      params.delete("id");
      const qs = params.toString();
      navigate(`/finance${qs ? `?${qs}` : ""}`, { replace: true });
    }
  };

  // Helper to commit commands with unified id/base_version tracking
  const submitFinanceCommand = useCallback(
    (id: string, baseVersion: number, operation: FinanceOperation) => {
      setEditorError(null);
      const body: FinanceMutationBody = {
        request_id: crypto.randomUUID(),
        id,
        base_version: baseVersion,
        operation,
      };
      void runtime.commit(
        "/finance/commands",
        "POST",
        body as unknown as Record<string, unknown>,
      );
    },
    [runtime],
  );

  // Open helpers
  const ensureReferenceAndDirectory = useCallback(
    async (own: SyncSession) => {
      if (own.offline) return;
      const latest = await io.api<FinanceAccountsResponse>(
        "/finance/accounts?limit=1&directory_only=true",
        "GET",
        undefined,
        own,
      );
      if (own !== io.session) return;
      updateReference(latest.reference);
      if (accountsSeqRef.current !== latest.reference_sequence) {
        await loadAccounts({ own, directoryOnly: true });
      }
    },
    [io, updateReference, loadAccounts],
  );

  const fetchAdjustBalance = useCallback(
    async (endpointId: string): Promise<AdjustBalanceState> => {
      const own = io.session;
      if (!own) throw financeFailure("unauthorized");
      const ep = flattenEndpoints(accountsRef.current).find(
        (item) => item.id === endpointId,
      );
      if (!ep) throw new Error("请刷新账户清单后重试。");
      const result = await io.api<FinanceEntryResponse>(
        `/finance/entries/${encodeURIComponent(ep.account.id)}`,
        "GET",
        undefined,
        own,
      );
      if (result.reference) updateReference(result.reference);
      const acc = result.finance as FinanceAccountSnapshot;
      const cur = acc.data?.currencies.find((c) => c.id === endpointId);
      const bal = result.balances?.[endpointId];
      if (!cur || !bal) {
        throw new Error(
          own.offline
            ? "此账户的精确余额未缓存，不能离线发起调整。"
            : "账户币种已移除或开账起始日之前余额未知，不能调整。",
        );
      }
      return {
        endpointId,
        endpointLabel: `${acc.data?.name ?? ""} / ${cur.currency}`,
        currency: cur.currency,
        startDate: cur.start_date,
        accountVersion: acc.version,
        expectedBalance: bal.exact,
      };
    },
    [io, updateReference],
  );

  const openAdjust = useCallback(
    async (endpointId: string, snapshot: FinanceTransactionSnapshot | null = null) => {
      const own = io.session;
      if (!own || own.offline || !moduleState.available) return;
      runtime.setPreparing(true);
      setEditorError(null);
      try {
        const balance = await fetchAdjustBalance(endpointId);
        if (own !== io.session) return;
        const id = snapshot?.id ?? crypto.randomUUID();
        activeEditorRef.current = "adjust";
        editorEntityIdRef.current = id;
        editorBaseVersionRef.current = snapshot?.version ?? 0;
        setAdjustEditor({
          target: { id, snapshot, balance },
          key: ++dialogKeyRef.current,
        });
      } catch (error) {
        notify("error", "无法打开余额调整", financeReadMessage(error));
      } finally {
        runtime.setPreparing(false);
      }
    },
    [io, moduleState.available, runtime, fetchAdjustBalance, notify],
  );

  const openTransactionEditor = useCallback(
    async (
      source: FinanceTransactionSnapshot | null,
      reused = false,
    ) => {
      const own = io.session;
      if (!own || own.offline || !moduleState.available) return;
      runtime.setPreparing(true);
      setEditorError(null);
      try {
        let snapshot: FinanceTransactionSnapshot | null = null;
        if (source) {
          const result = await io.api<FinanceEntryResponse>(
            `/finance/entries/${encodeURIComponent(source.id)}`,
            "GET",
            undefined,
            own,
          );
          if (own !== io.session) return;
          updateReference(result.reference);
          const loaded = result.finance as FinanceTransactionSnapshot;
          if (!loaded || loaded.deleted) {
            throw financeFailure("finance_deleted");
          }
          if (accountsSeqRef.current !== result.reference_sequence) {
            await loadAccounts({ own, directoryOnly: true });
          }
          if (loaded.data?.kind === "adjustment") {
            if (reused) {
              throw new Error("余额调整须重新核对当前余额，不能复用为交易。");
            }
            const epId = (loaded.data.from ?? loaded.data.to)?.endpoint;
            if (!epId) throw new Error("无法确定原余额调整的账户币种。");
            const balance = await fetchAdjustBalance(epId);
            activeEditorRef.current = "adjust";
            editorEntityIdRef.current = loaded.id;
            editorBaseVersionRef.current = loaded.version;
            setAdjustEditor({
              target: { id: loaded.id, snapshot: loaded, balance },
              key: ++dialogKeyRef.current,
            });
            return;
          }
          snapshot = loaded;
        } else {
          await ensureReferenceAndDirectory(own);
        }
        if (own !== io.session) return;
        const targetId = reused || !snapshot ? crypto.randomUUID() : snapshot.id;
        const baseVer = reused || !snapshot ? 0 : snapshot.version;
        activeEditorRef.current = "tx";
        editorEntityIdRef.current = targetId;
        editorBaseVersionRef.current = baseVer;
        setTxEditor({
          target: {
            id: targetId,
            snapshot: reused ? null : snapshot,
            source: reused ? snapshot?.data : null,
            reused,
          },
          key: ++dialogKeyRef.current,
        });
      } catch (error) {
        notify("error", "无法打开记账表单", financeReadMessage(error));
      } finally {
        runtime.setPreparing(false);
      }
    },
    [
      io,
      moduleState.available,
      runtime,
      updateReference,
      loadAccounts,
      fetchAdjustBalance,
      ensureReferenceAndDirectory,
      notify,
    ],
  );

  // Execute queued ?create=transaction intent once session & reference are ready.
  useEffect(() => {
    if (!createIntentRef.current || activeTab !== "history") return;
    if (moduleState.mode === "offline" || moduleState.mode === "signed-out" ||
        moduleState.mode === "failed" || !navigator.onLine) {
      createIntentRef.current = false;
      notify("warning", "暂时无法新建交易", "请登录并联网后重试。");
      return;
    }
    if (!moduleState.online) return;
    createIntentRef.current = false;
    const own = io.session;
    queueMicrotask(async () => {
      if (!own || own !== io.session) return;
      if (!loadedViewsRef.current.has("history")) {
        try {
          await loadTab("history", { own });
        } catch (error) {
          if (own === io.session) runtime.setStatus(financeReadMessage(error), true);
          return;
        }
      }
      if (own === io.session && !own.offline && navigator.onLine) {
        await openTransactionEditor(null, false);
      }
    });
  }, [locationKey, moduleState.online, moduleState.mode, activeTab, openTransactionEditor, io, notify, loadTab, runtime]);

  const openAccountEditor = useCallback(
    async (accountId: string | null) => {
      const own = io.session;
      if (!own || own.offline || !moduleState.available) return;
      runtime.setPreparing(true);
      setEditorError(null);
      try {
        let snapshot: FinanceAccountSnapshot | null = null;
        if (accountId) {
          const r = await io.api<FinanceEntryResponse>(
            `/finance/entries/${encodeURIComponent(accountId)}`,
            "GET",
            undefined,
            own,
          );
          if (own !== io.session) return;
          updateReference(r.reference);
          snapshot = r.finance as FinanceAccountSnapshot;
          if (!snapshot || snapshot.deleted) {
            throw financeFailure("finance_deleted");
          }
        } else {
          await ensureReferenceAndDirectory(own);
        }
        if (own !== io.session) return;
        const id = snapshot?.id ?? crypto.randomUUID();
        activeEditorRef.current = "account";
        editorEntityIdRef.current = id;
        editorBaseVersionRef.current = snapshot?.version ?? 0;
        setAccountEditor({
          target: { id, snapshot },
          key: ++dialogKeyRef.current,
        });
      } catch (error) {
        notify("error", "无法打开账户表单", financeReadMessage(error));
      } finally {
        runtime.setPreparing(false);
      }
    },
    [io, moduleState.available, runtime, updateReference, ensureReferenceAndDirectory, notify],
  );

  const openBudgetEditor = useCallback(
    (summary: FinanceMonthCurrencySummary | null) => {
      if (!monthData || !moduleState.online) return;
      const usedSet = new Set(monthData.categories.map((c) => c.currency));
      const available = monthData.currencies
        .filter((item) => !item.budget)
        .sort((a, b) => Number(usedSet.has(b.currency)) - Number(usedSet.has(a.currency)))
        .map((item) => item.currency);

      let chosen: FinanceMonthCurrencySummary | undefined = summary ?? undefined;
      if (!chosen) {
        const firstCode = available[0];
        if (!firstCode) return;
        chosen = monthData.currencies.find((c) => c.currency === firstCode);
      }
      if (!chosen) return;
      const existing = chosen.budget;
      const id = existing?.id ?? crypto.randomUUID();
      setEditorError(null);
      activeEditorRef.current = "budget";
      editorEntityIdRef.current = id;
      editorBaseVersionRef.current = existing?.version ?? 0;
      setBudgetEditor({
        target: {
          id,
          month: monthData.month,
          currency: chosen.currency,
          availableCurrencies: existing ? [] : available,
          snapshot: existing,
        },
        key: ++dialogKeyRef.current,
      });
    },
    [monthData, moduleState.online],
  );

  const openBillPlanEditor = useCallback(
    async (planId: string | null) => {
      const own = io.session;
      if (!own || own.offline || !moduleState.available) return;
      runtime.setPreparing(true);
      setEditorError(null);
      try {
        await ensureReferenceAndDirectory(own);
        let snapshot: FinanceBillPlanSnapshot | null = null;
        if (planId) {
          const r = await io.api<FinanceEntryResponse>(
            `/finance/entries/${encodeURIComponent(planId)}`,
            "GET",
            undefined,
            own,
          );
          if (own !== io.session) return;
          updateReference(r.reference);
          snapshot = r.finance as FinanceBillPlanSnapshot;
          if (!snapshot || snapshot.deleted) {
            throw financeFailure("bill_deleted");
          }
        }
        if (own !== io.session) return;
        const id = snapshot?.id ?? crypto.randomUUID();
        activeEditorRef.current = "bill";
        editorEntityIdRef.current = id;
        editorBaseVersionRef.current = snapshot?.version ?? 0;
        setBillPlanEditor({
          target: { id, snapshot },
          key: ++dialogKeyRef.current,
        });
      } catch (error) {
        notify("error", "无法打开周期计划", financeReadMessage(error));
      } finally {
        runtime.setPreparing(false);
      }
    },
    [io, moduleState.available, runtime, ensureReferenceAndDirectory, updateReference, notify],
  );

  const openBillPeriod = useCallback(
    async (planId: string, month: string) => {
      const own = io.session;
      if (!own || !moduleState.session) return;
      runtime.setPreparing(true);
      setEditorError(null);
      try {
        const r = await io.api<BillPeriodDetailResponse>(
          `/finance/bills/${encodeURIComponent(planId)}/periods/${encodeURIComponent(month)}`,
          "GET",
          undefined,
          own,
        );
        if (own !== io.session) return;
        updateReference(r.reference);
        if (
          !own.offline &&
          (r.period.status === "due" || r.period.status === "overdue") &&
          accountsSeqRef.current !== r.reference_sequence
        ) {
          await loadAccounts({ own, directoryOnly: true });
        }
        if (own !== io.session) return;
        activeEditorRef.current = "bill-period";
        editorEntityIdRef.current = r.period.id;
        editorBaseVersionRef.current = r.period.version;
        setBillPeriodTarget({
          period: r.period,
          key: ++dialogKeyRef.current,
        });
      } catch (error) {
        notify("error", "无法打开账期详情", financeReadMessage(error));
      } finally {
        runtime.setPreparing(false);
      }
    },
    [io, moduleState.session, runtime, updateReference, loadAccounts, notify],
  );

  const handleTabChange = (value: string) => {
    const nextTab = value as FinanceTabKey;
    setActiveTab(nextTab);
    activeTabRef.current = nextTab;
    writeRememberedFinanceTab(nextTab);
    const own = io.session;
    if (
      own &&
      (nextTab === "history" || !loadedViewsRef.current.has(nextTab)) &&
      !io.busy &&
      !io.accessing &&
      !io.pending &&
      !io.completion
    ) {
      runtime.setBusy(true);
      void loadTab(nextTab, { own })
        .catch((error) => {
          runtime.setStatus(financeReadMessage(error), true);
        })
        .finally(() => {
          if (own === io.session) runtime.setBusy(false);
        });
    }
  };

  const runRead = useCallback(
    async (action: (own: SyncSession) => Promise<void>) => {
      const own = io.session;
      if (!own || io.busy || io.accessing || io.pending || io.completion) return;
      runtime.setBusy(true);
      try {
        await action(own);
      } catch (error) {
        if (own === io.session) {
          const msg = financeReadMessage(error);
          runtime.setStatus(msg, true);
          notify("error", "读取失败", msg);
        }
      } finally {
        if (own === io.session) runtime.setBusy(false);
      }
    },
    [io, runtime, notify],
  );

  const controlsLocked =
    !moduleState.session ||
    moduleState.busy ||
    moduleState.accessing ||
    moduleState.preparing ||
    moduleState.isPendingWrite ||
    Boolean(moduleState.settlementStage);
  const writeLocked = controlsLocked;
  const offline = Boolean(moduleState.session?.offline);
  const periodPageNumber = periodApplied ? periodApplied.pages.length : 1;
  const plansPageNumber = plansCursors.length;

  return (
    <div className="space-y-5">
      <div className="flex flex-col gap-2 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-ink">
            记账
          </h1>
          <p className="mt-1 flex flex-wrap items-center gap-2 text-xs text-ink-secondary tabular-nums">
            <span>
              {reference
                ? `记账参考日期 ${reference.today} · ${reference.time_zone}`
                : `工作台时区 ${displayZone}`}
            </span>
            {offline ? <Badge variant="warning">离线副本</Badge> : null}
          </p>
        </div>
      </div>

      <WriteRecoveryBanner
        isPendingWrite={moduleState.isPendingWrite}
        settlementStage={moduleState.settlementStage}
        settlementError={moduleState.settlementError}
        busy={moduleState.busy}
        offline={offline}
        onRetryPending={() => void runtime.sendPending()}
        onRetrySettlement={() => void runtime.retrySettlement()}
      />

      <Tabs value={activeTab} onValueChange={handleTabChange}>
        <TabsList aria-label="记账视图" className="w-full justify-start overflow-x-auto sm:w-auto">
          <TabsTrigger value="history">
            <History className="size-3.5" />
            <span>流水</span>
          </TabsTrigger>
          <TabsTrigger value="accounts">
            <Wallet className="size-3.5" />
            <span>账户</span>
          </TabsTrigger>
          <TabsTrigger value="bills">
            <Repeat className="size-3.5" />
            <span>周期账单</span>
          </TabsTrigger>
          <TabsTrigger value="month">
            <PieChart className="size-3.5" />
            <span>预算与汇总</span>
          </TabsTrigger>
        </TabsList>

        <TabsContent value="history">
          <HistoryTab
            data={historyData}
            offset={historyOffset}
            appliedFilter={historyFilter}
            accounts={accounts}
            endpoints={endpoints}
            categories={categories}
            loading={historyLoading}
            error={historyError}
            staleSequence={historyStale}
            readingLabel={historyReadingLabel}
            controlsLocked={controlsLocked}
            writeLocked={writeLocked}
            offline={offline}
            onApplyFilter={(filter) => {
              void runRead((own) =>
                loadHistory({ own, filter, offset: 0, atSequence: null }),
              );
            }}
            onPage={(delta) => {
              void runRead((own) =>
                loadHistory({
                  own,
                  filter: historyFilterRef.current,
                  offset: Math.max(0, historyOffsetRef.current + delta),
                  atSequence: historySeqRef.current,
                }),
              );
            }}
            onRefreshFirst={() => {
              void runRead((own) =>
                loadHistory({
                  own,
                  filter: historyFilterRef.current,
                  offset: 0,
                  atSequence: null,
                }),
              );
            }}
            onNewTransaction={() => void openTransactionEditor(null, false)}
            onNewAccount={() => void openAccountEditor(null)}
            onOpenDetail={(snapshot) => setDetailTx(snapshot)}
            onReuseTransaction={(snapshot) =>
              void openTransactionEditor(snapshot, true)
            }
            onReconnect={() => void runtime.reconnectOnline()}
          />
        </TabsContent>

        <TabsContent value="accounts">
          <AccountsTab
            accounts={accounts}
            balances={balances}
            cacheLabel={accountsCacheLabel}
            loading={accountsLoading}
            error={accountsError}
            writeLocked={writeLocked}
            offline={offline}
            onNewAccount={() => void openAccountEditor(null)}
            onEditAccount={(accountId) => void openAccountEditor(accountId)}
            onAdjustEndpoint={(endpointId) => void openAdjust(endpointId, null)}
            onRetry={() =>
              void runRead((own) => loadAccounts({ own, directoryOnly: false }))
            }
          />
        </TabsContent>

        <TabsContent value="bills">
          <BillsTab
            periodsData={periodsData}
            periodFilter={periodFilter}
            periodPageNumber={periodPageNumber}
            periodHasReturnTo={Boolean(periodReturnTo)}
            periodLoading={periodsLoading}
            periodError={periodsError}
            periodStale={periodsStale}
            plansData={plansData}
            plansIncludeDeleted={plansIncludeDeleted}
            plansPageNumber={plansPageNumber}
            plansLoading={plansLoading}
            plansError={plansError}
            plansStale={plansStale}
            knownPlans={knownPlans}
            endpoints={endpoints}
            controlsLocked={controlsLocked}
            writeLocked={writeLocked}
            offline={offline}
            onQueryPeriods={(filter) =>
              void runRead((own) =>
                loadBillPeriods({ own, filter, direction: 0, source: null }),
              )
            }
            onPagePeriods={(delta) =>
              void runRead((own) =>
                loadBillPeriods({ own, direction: delta }),
              )
            }
            onResetPeriods={() =>
              void runRead((own) => {
                const ret = periodReturnToRef.current;
                return loadBillPeriods({
                  own,
                  filter: ret?.filter ?? DEFAULT_BILL_PERIOD_FILTER,
                  resume: ret && ret.pages.length > 1 ? ret : null,
                  source: null,
                });
              })
            }
            onOpenPeriod={(period) =>
              void openBillPeriod(period.plan_id, period.month)
            }
            onQueryPlans={(includeDeleted) =>
              void runRead((own) =>
                loadBillPlans({ own, includeDeleted, direction: 0 }),
              )
            }
            onPagePlans={(delta) =>
              void runRead((own) => loadBillPlans({ own, direction: delta }))
            }
            onNewBill={() => void openBillPlanEditor(null)}
            onEditBill={(planId) => void openBillPlanEditor(planId)}
            onShowProcessedForPlan={(plan) =>
              void runRead((own) =>
                loadBillPeriods({
                  own,
                  filter: {
                    status: "processed",
                    plan_id: plan.id,
                    start_date: "",
                    end_date: "",
                  },
                  direction: 0,
                  source: periodReturnToRef.current ?? periodAppliedRef.current,
                }),
              )
            }
          />
        </TabsContent>

        <TabsContent value="month">
          <BudgetsTab
            month={selectedMonth}
            data={monthData}
            reference={reference}
            cacheLabel={monthCacheLabel}
            loading={monthLoading}
            error={monthError}
            controlsLocked={controlsLocked}
            writeLocked={writeLocked}
            offline={offline}
            onSelectMonth={(nextMonth) => {
              void runRead((own) => loadMonth({ own, month: nextMonth }));
            }}
            onNewBudget={() => openBudgetEditor(null)}
            onEditBudget={(summary) => openBudgetEditor(summary)}
          />
        </TabsContent>
      </Tabs>

      {/* Read-only transaction detail dialog */}
      <TransactionDetailDialog
        snapshot={detailTx}
        endpoints={endpoints}
        writeLocked={writeLocked}
        offline={offline}
        onClose={() => setDetailTx(null)}
        onEdit={(snapshot) => {
          setDetailTx(null);
          void openTransactionEditor(snapshot, false);
        }}
        onReuse={(snapshot) => {
          setDetailTx(null);
          void openTransactionEditor(snapshot, true);
        }}
      />

      {/* Transaction editor */}
      {txEditor && moduleState.session && reference ? (
        <TransactionEditorDialog
          key={txEditor.key}
          target={txEditor.target}
          generation={moduleState.session.generation}
          reference={reference}
          endpoints={endpoints}
          categories={categories}
          offline={offline}
          busy={moduleState.busy}
          blocked={writeLocked}
          isPendingWrite={moduleState.isPendingWrite}
          settlementStage={moduleState.settlementStage}
          settlementError={moduleState.settlementError}
          externalError={editorError}
          onClearExternalError={() => setEditorError(null)}
          onSubmit={(data: FinanceTransactionData) =>
            submitFinanceCommand(
              txEditor.target.id,
              txEditor.target.snapshot?.version ?? 0,
              { type: "put", data },
            )
          }
          onDelete={() => {
            if (!txEditor.target.snapshot) return;
            submitFinanceCommand(
              txEditor.target.id,
              txEditor.target.snapshot.version,
              { type: "delete" },
            );
          }}
          onReload={async () => {
            if (!txEditor.target.snapshot) return;
            await openTransactionEditor(txEditor.target.snapshot, false);
          }}
          onRetryPending={() => void runtime.sendPending()}
          onRetrySettlement={() => void runtime.retrySettlement()}
          onClose={closeAllEditors}
        />
      ) : null}

      {/* Account editor */}
      {accountEditor && reference ? (
        <AccountEditorDialog
          key={accountEditor.key}
          target={accountEditor.target}
          reference={reference}
          offline={offline}
          busy={moduleState.busy}
          blocked={writeLocked}
          isPendingWrite={moduleState.isPendingWrite}
          settlementStage={moduleState.settlementStage}
          settlementError={moduleState.settlementError}
          externalError={editorError}
          onClearExternalError={() => setEditorError(null)}
          onSubmit={(data: FinanceAccountData) =>
            submitFinanceCommand(
              accountEditor.target.id,
              accountEditor.target.snapshot?.version ?? 0,
              { type: "put", data },
            )
          }
          onDelete={() => {
            if (!accountEditor.target.snapshot) return;
            submitFinanceCommand(
              accountEditor.target.id,
              accountEditor.target.snapshot.version,
              { type: "delete" },
            );
          }}
          onReload={async () => {
            await openAccountEditor(accountEditor.target.snapshot?.id ?? null);
          }}
          onRetryPending={() => void runtime.sendPending()}
          onRetrySettlement={() => void runtime.retrySettlement()}
          onClose={closeAllEditors}
        />
      ) : null}

      {/* Balance adjust dialog */}
      {adjustEditor && reference ? (
        <BalanceAdjustDialog
          key={adjustEditor.key}
          target={adjustEditor.target}
          reference={reference}
          endpoints={endpoints}
          offline={offline}
          busy={moduleState.busy}
          switching={adjustSwitching}
          blocked={writeLocked}
          isPendingWrite={moduleState.isPendingWrite}
          settlementStage={moduleState.settlementStage}
          settlementError={moduleState.settlementError}
          externalError={editorError}
          onClearExternalError={() => setEditorError(null)}
          onSwitchEndpoint={async (endpointId) => {
            setAdjustSwitching(true);
            try {
              const nextBalance = await fetchAdjustBalance(endpointId);
              setAdjustEditor((prev) =>
                prev
                  ? {
                      ...prev,
                      target: { ...prev.target, balance: nextBalance },
                    }
                  : null,
              );
            } catch (error) {
              setEditorError(financeReadMessage(error));
            } finally {
              setAdjustSwitching(false);
            }
          }}
          onSubmit={(payload) =>
            submitFinanceCommand(
              adjustEditor.target.id,
              adjustEditor.target.snapshot?.version ?? 0,
              { type: "adjust", ...payload },
            )
          }
          onDelete={() => {
            if (!adjustEditor.target.snapshot) return;
            submitFinanceCommand(
              adjustEditor.target.id,
              adjustEditor.target.snapshot.version,
              { type: "delete" },
            );
          }}
          onReload={async () => {
            const snap = adjustEditor.target.snapshot;
            const epId = adjustEditor.target.balance.endpointId;
            setAdjustSwitching(true);
            try {
              let latestSnap = snap;
              if (snap) {
                const r = await io.api<FinanceEntryResponse>(
                  `/finance/entries/${encodeURIComponent(snap.id)}`,
                );
                latestSnap = r.finance as FinanceTransactionSnapshot;
                if (latestSnap.deleted) throw financeFailure("finance_deleted");
              }
              const nextBalance = await fetchAdjustBalance(epId);
              setAdjustEditor((prev) =>
                prev
                  ? {
                      target: {
                        id: prev.target.id,
                        snapshot: latestSnap,
                        balance: nextBalance,
                      },
                      key: ++dialogKeyRef.current,
                    }
                  : null,
              );
              setEditorError(null);
            } catch (error) {
              setEditorError(financeReadMessage(error));
            } finally {
              setAdjustSwitching(false);
            }
          }}
          onRetryPending={() => void runtime.sendPending()}
          onRetrySettlement={() => void runtime.retrySettlement()}
          onClose={closeAllEditors}
        />
      ) : null}

      {/* Budget editor */}
      {budgetEditor ? (
        <BudgetEditorDialog
          key={budgetEditor.key}
          target={budgetEditor.target}
          offline={offline}
          busy={moduleState.busy}
          blocked={writeLocked}
          isPendingWrite={moduleState.isPendingWrite}
          settlementStage={moduleState.settlementStage}
          settlementError={moduleState.settlementError}
          externalError={editorError}
          onClearExternalError={() => setEditorError(null)}
          onSubmit={(data: FinanceBudgetData) =>
            submitFinanceCommand(
              budgetEditor.target.id,
              budgetEditor.target.snapshot?.version ?? 0,
              { type: "put", data },
            )
          }
          onDelete={() => {
            if (!budgetEditor.target.snapshot) return;
            submitFinanceCommand(
              budgetEditor.target.id,
              budgetEditor.target.snapshot.version,
              { type: "delete" },
            );
          }}
          onReload={async () => {
            try {
              const r = await io.api<FinanceMonthResponse>(
                `/finance/month?month=${encodeURIComponent(budgetEditor.target.month)}`,
              );
              setMonthData(r);
              const matched = r.currencies.find(
                (c) => c.currency === budgetEditor.target.currency,
              );
              if (
                !matched ||
                (budgetEditor.target.snapshot && !matched.budget)
              ) {
                throw new Error("原预算不可用，请刷新月份后核对。");
              }
              const avail = r.currencies
                .filter((c) => !c.budget)
                .map((c) => c.currency as FinanceCurrencyCode);
              setBudgetEditor({
                target: {
                  id: matched.budget?.id ?? budgetEditor.target.id,
                  month: r.month,
                  currency: matched.currency,
                  availableCurrencies: matched.budget ? [] : avail,
                  snapshot: matched.budget,
                },
                key: ++dialogKeyRef.current,
              });
              setEditorError(null);
            } catch (error) {
              setEditorError(financeReadMessage(error));
            }
          }}
          onRetryPending={() => void runtime.sendPending()}
          onRetrySettlement={() => void runtime.retrySettlement()}
          onClose={closeAllEditors}
        />
      ) : null}

      {/* Bill plan editor */}
      {billPlanEditor && reference ? (
        <BillPlanEditorDialog
          key={billPlanEditor.key}
          target={billPlanEditor.target}
          reference={reference}
          endpoints={endpoints}
          offline={offline}
          busy={moduleState.busy}
          blocked={writeLocked}
          isPendingWrite={moduleState.isPendingWrite}
          settlementStage={moduleState.settlementStage}
          settlementError={moduleState.settlementError}
          externalError={editorError}
          onClearExternalError={() => setEditorError(null)}
          onCreate={(payload) =>
            submitFinanceCommand(
              billPlanEditor.target.id,
              0,
              { type: "create_bill", ...payload },
            )
          }
          onEdit={(payload) => {
            if (!billPlanEditor.target.snapshot) return;
            submitFinanceCommand(
              billPlanEditor.target.id,
              billPlanEditor.target.snapshot.version,
              { type: "edit_bill", ...payload },
            );
          }}
          onEnd={() => {
            if (!billPlanEditor.target.snapshot) return;
            submitFinanceCommand(
              billPlanEditor.target.id,
              billPlanEditor.target.snapshot.version,
              { type: "end_bill" },
            );
          }}
          onDelete={() => {
            if (!billPlanEditor.target.snapshot) return;
            submitFinanceCommand(
              billPlanEditor.target.id,
              billPlanEditor.target.snapshot.version,
              { type: "delete" },
            );
          }}
          onReload={async () => {
            await openBillPlanEditor(billPlanEditor.target.snapshot?.id ?? null);
          }}
          onRetryPending={() => void runtime.sendPending()}
          onRetrySettlement={() => void runtime.retrySettlement()}
          onClose={closeAllEditors}
        />
      ) : null}

      {/* Bill period confirmation / detail dialog */}
      {billPeriodTarget && reference ? (
        <BillPeriodDialog
          key={billPeriodTarget.key}
          period={billPeriodTarget.period}
          reference={reference}
          endpoints={endpoints}
          offline={offline}
          busy={moduleState.busy}
          blocked={writeLocked}
          isPendingWrite={moduleState.isPendingWrite}
          settlementStage={moduleState.settlementStage}
          settlementError={moduleState.settlementError}
          externalError={editorError}
          onClearExternalError={() => setEditorError(null)}
          onConfirmBill={(payload) => {
            const p = billPeriodTarget.period;
            submitFinanceCommand(p.id, p.version, {
              type: "confirm_bill",
              plan_id: p.plan_id,
              plan_version: p.plan_version,
              month: p.month,
              ...payload,
            });
          }}
          onSkipBill={() => {
            const p = billPeriodTarget.period;
            submitFinanceCommand(p.id, p.version, {
              type: "skip_bill",
              plan_id: p.plan_id,
              plan_version: p.plan_version,
              month: p.month,
            });
          }}
          onOpenLinkedTransaction={(txId) => {
            const linked = billPeriodTarget.period.transaction;
            closeAllEditors();
            if (linked && !linked.deleted && linked.id === txId) {
              void openTransactionEditor(linked, false);
            }
          }}
          onReload={async () => {
            const p = billPeriodTarget.period;
            await openBillPeriod(p.plan_id, p.month);
          }}
          onRetryPending={() => void runtime.sendPending()}
          onRetrySettlement={() => void runtime.retrySettlement()}
          onClose={closeAllEditors}
        />
      ) : null}

      {/* Read-only cross-module deep link dialog */}
      <FinanceReferenceDialog
        open={refDialog.open}
        snapshot={refDialog.snapshot}
        balances={refDialog.balances}
        endpoints={endpoints}
        error={refDialog.error}
        loading={refDialog.loading}
        offline={offline}
        onClose={closeReferenceDialog}
      />
    </div>
  );
}
