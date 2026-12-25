export type FinanceCurrencyCode =
  | "CNY"
  | "GBP"
  | "USD"
  | "EUR"
  | "JPY"
  | "HKD"
  | "SGD"
  | "AUD";

export type FinanceTabKey = "history" | "accounts" | "bills" | "month";

export type FinanceEntryKind =
  | "account"
  | "transaction"
  | "budget"
  | "bill_plan"
  | "bill_period";

export type FinanceTransactionKind =
  | "income"
  | "expense"
  | "transfer"
  | "adjustment";

export type BillKind = "income" | "expense";

export type BillPeriodStatus =
  | "future"
  | "due"
  | "overdue"
  | "skipped"
  | "confirmed"
  | "transaction_deleted";

export type BillFilterStatus =
  | "pending"
  | "due"
  | "overdue"
  | "future"
  | "processed";

export interface FinanceReference {
  as_of: string;
  today: string;
  time_zone: string;
}

export interface ExactAmount {
  exact: string;
  display: string;
}

export interface FinanceCurrencyConfig {
  id: string;
  currency: FinanceCurrencyCode;
  initial: string;
  start_date: string;
}

export interface FinanceAccountData {
  type: "account";
  name: string;
  currencies: FinanceCurrencyConfig[];
}

export interface FinanceLeg {
  endpoint: string;
  amount: string;
}

export interface FinanceTransactionData {
  type: "transaction";
  kind: FinanceTransactionKind;
  date: string;
  minute: string;
  from: FinanceLeg | null;
  to: FinanceLeg | null;
  category: string;
  note: string;
  included_in_budget: boolean;
}

export interface FinanceTransactionPayload {
  kind: FinanceTransactionKind;
  date: string;
  minute: string;
  from: FinanceLeg | null;
  to: FinanceLeg | null;
  category: string;
  note: string;
  included_in_budget: boolean;
}

export interface FinanceBudgetData {
  type: "budget";
  month: string;
  currency: FinanceCurrencyCode;
  limit: string;
}

export interface BillTerms {
  name: string;
  day: number;
  kind: BillKind;
  currency: FinanceCurrencyCode;
  endpoint: string;
  amount: string;
  category: string;
  note: string;
  included_in_budget: boolean;
}

export interface BillRevision {
  from_month: string;
  terms: BillTerms;
  end_date: string | null;
}

export interface BillPlanData {
  type: "bill_plan";
  start_month: string;
  revisions: BillRevision[];
  ended_on: string | null;
}

export type BillHandling =
  | { status: "skipped" }
  | {
      status: "confirmed";
      transaction_id: string;
      actual: FinanceTransactionPayload;
    };

export interface BillPeriodData {
  type: "bill_period";
  plan_id: string;
  month: string;
  due_date: string;
  plan_version: number;
  terms: BillTerms;
  handled_at: string;
  handled_zone?: string;
  handling: BillHandling;
}

export type FinanceData =
  | FinanceAccountData
  | FinanceTransactionData
  | FinanceBudgetData
  | BillPlanData
  | BillPeriodData;

export interface FinanceSnapshotBase<K extends FinanceEntryKind, D extends FinanceData> {
  id: string;
  kind: K;
  version: number;
  deleted: boolean;
  created_at: string;
  updated_at: string;
  data: D | null;
}

export type FinanceAccountSnapshot = FinanceSnapshotBase<"account", FinanceAccountData>;
export type FinanceTransactionSnapshot = FinanceSnapshotBase<"transaction", FinanceTransactionData>;
export type FinanceBudgetSnapshot = FinanceSnapshotBase<"budget", FinanceBudgetData>;
export type FinanceBillPlanSnapshot = FinanceSnapshotBase<"bill_plan", BillPlanData>;
export type FinanceBillPeriodSnapshot = FinanceSnapshotBase<"bill_period", BillPeriodData>;

export type FinanceSnapshot =
  | FinanceAccountSnapshot
  | FinanceTransactionSnapshot
  | FinanceBudgetSnapshot
  | FinanceBillPlanSnapshot
  | FinanceBillPeriodSnapshot;

export interface FinanceEndpointInfo extends FinanceCurrencyConfig {
  account: FinanceAccountSnapshot;
}

export interface FinanceEntryResponse {
  finance: FinanceSnapshot;
  balances?: Record<string, ExactAmount | null>;
  reference: FinanceReference;
  reference_sequence: number;
}

export interface FinanceAccountsResponse {
  accounts: FinanceAccountSnapshot[];
  balances?: Record<string, ExactAmount | null>;
  has_more: boolean;
  next_after: string | null;
  reference: FinanceReference;
  reference_sequence: number;
}

export interface FinanceDailyCurrencyTotal {
  currency: FinanceCurrencyCode;
  income?: ExactAmount;
  expense?: ExactAmount;
}

export interface FinanceDailyRow {
  date: string;
  currencies: FinanceDailyCurrencyTotal[];
}

export interface FinanceTransactionsResponse {
  transactions: FinanceTransactionSnapshot[];
  total: number;
  daily: FinanceDailyRow[];
  has_more: boolean;
  next_offset: number;
  reference: FinanceReference;
  reference_sequence: number;
}

export interface FinanceCategoriesResponse {
  categories: string[];
}

export interface FinanceMonthCurrencySummary {
  currency: FinanceCurrencyCode;
  income: ExactAmount;
  expense: ExactAmount;
  net: ExactAmount;
  budget_used: ExactAmount;
  budget: FinanceBudgetSnapshot | null;
  remaining: ExactAmount | null;
}

export interface FinanceMonthCategoryTotal {
  currency: FinanceCurrencyCode;
  category: string;
  kind: "income" | "expense";
  amount: ExactAmount;
}

export interface FinanceMonthResponse {
  month: string;
  currencies: FinanceMonthCurrencySummary[];
  categories: FinanceMonthCategoryTotal[];
  reference: FinanceReference;
  reference_sequence: number;
}

export interface BillPlansResponse {
  plans: FinanceBillPlanSnapshot[];
  has_more: boolean;
  next_after: string | null;
  reference: FinanceReference;
  reference_sequence: number;
}

export interface BillPeriodProjection {
  id: string;
  plan_id: string;
  month: string;
  due_date: string;
  terms: BillTerms;
  status: BillPeriodStatus;
  version: number;
  plan_version: number;
  original_plan_version: number;
  plan_deleted: boolean;
  finance: FinanceBillPeriodSnapshot | null;
  transaction: FinanceTransactionSnapshot | null;
  default_endpoint_valid: boolean;
  default_account_version: number | null;
}

export interface BillPeriodCursor {
  after_date: string;
  after_id: string;
}

export interface BillPeriodsResponse {
  periods: BillPeriodProjection[];
  has_more: boolean;
  next: BillPeriodCursor | null;
  reference: FinanceReference;
  reference_sequence: number;
  examined: number;
  bounds: { start_date: string; end_date: string };
  status: BillFilterStatus;
}

export interface BillPeriodDetailResponse {
  period: BillPeriodProjection;
  plan: FinanceBillPlanSnapshot;
  reference: FinanceReference;
  reference_sequence: number;
}

export interface HistoryFilterState {
  start_date: string;
  end_date: string;
  account: string;
  category: string | null;
  note: string;
  currency: FinanceCurrencyCode;
  amount_mode: "range" | "exact";
  min_amount: string;
  max_amount: string;
  exact_amount: string;
  types: FinanceTransactionKind[];
}

export interface BillPeriodFilterState {
  status: BillFilterStatus;
  plan_id: string;
  start_date: string;
  end_date: string;
}

export type FinanceOperation =
  | { type: "put"; data: FinanceAccountData | FinanceTransactionData | FinanceBudgetData }
  | { type: "delete" }
  | {
      type: "adjust";
      endpoint: string;
      account_version: number;
      expected_balance: string;
      target_balance: string;
      date: string;
      minute: string;
      note: string;
    }
  | {
      type: "create_bill";
      start_month: string;
      terms: BillTerms;
      end_date: string | null;
    }
  | {
      type: "edit_bill";
      terms: BillTerms;
      end_date: string | null;
    }
  | { type: "end_bill" }
  | {
      type: "skip_bill";
      plan_id: string;
      plan_version: number;
      month: string;
    }
  | {
      type: "confirm_bill";
      plan_id: string;
      plan_version: number;
      month: string;
      account_version: number;
      transaction: FinanceTransactionPayload;
    };

export interface FinanceMutationBody {
  request_id: string;
  id: string;
  base_version: number;
  operation: FinanceOperation;
}

export interface FinanceReceiptChange {
  sequence: number;
  finance: FinanceSnapshot;
}

export interface FinanceCommandResponse {
  finance: FinanceSnapshot | null;
  sequence: number | null;
  unchanged?: boolean;
  reference_sequence: number;
  changes?: FinanceReceiptChange[];
}

export type BudgetHealthState = "normal" | "near" | "exhausted" | "over";

export interface BudgetMetrics {
  state: BudgetHealthState;
  stateLabel: string;
  percentLabel: string;
  progressPermille: number;
  over: boolean;
  diffExact: string;
}

export const ALL_TRANSACTION_TYPES: FinanceTransactionKind[] = [
  "income",
  "expense",
  "transfer",
  "adjustment",
];

export const DEFAULT_HISTORY_FILTER: HistoryFilterState = {
  start_date: "",
  end_date: "",
  account: "",
  category: null,
  note: "",
  currency: "CNY",
  amount_mode: "range",
  min_amount: "",
  max_amount: "",
  exact_amount: "",
  types: [...ALL_TRANSACTION_TYPES],
};

export const DEFAULT_BILL_PERIOD_FILTER: BillPeriodFilterState = {
  status: "pending",
  plan_id: "",
  start_date: "",
  end_date: "",
};
