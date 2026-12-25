import {
  validCompositeReceipt,
  validUnchangedReceipt,
  validVersionReceipt,
} from "@/core/api";
import type { OfflinePolicy } from "@/core/offline";
import type { ModuleSyncSchema } from "@/core/sync";
import {
  HubError,
  type ErrorFactory,
  type PendingWriteItem,
  type SnapshotRecord,
  type SyncSession,
} from "@/core/types";
import {
  isValidIsoDate,
  isValidIsoMonth,
  isValidMinute,
  parseExactMoney,
} from "./money";
import type {
  BillPeriodStatus,
  FinanceAccountSnapshot,
  FinanceCurrencyCode,
  FinanceEndpointInfo,
  FinanceSnapshot,
  FinanceTransactionKind,
} from "./types";

export const FINANCE_CURRENCIES: FinanceCurrencyCode[] = [
  "CNY",
  "GBP",
  "USD",
  "EUR",
  "JPY",
  "HKD",
  "SGD",
  "AUD",
];

export const FINANCE_KIND_LABELS: Record<FinanceTransactionKind, string> = {
  income: "收入",
  expense: "支出",
  transfer: "转账",
  adjustment: "余额调整",
};

export const BILL_STATUS_LABELS: Record<BillPeriodStatus, string> = {
  future: "未来计划",
  due: "今天到期",
  overdue: "逾期待处理",
  skipped: "已跳过",
  confirmed: "已确认",
  transaction_deleted: "已确认／交易已删除",
};

export const FINANCE_ERROR_MESSAGES: Record<string, string> = {
  offline_cache_miss: "当前范围未缓存，请联网读取后再离线查看。",
  offline_unavailable: "此操作需要联网。",
  offline_pending_requires_connection:
    "结果尚未确认的原请求须联网后原样重试。",
  version_conflict: "服务器上的内容已变更，请核对最新版本后再保存。",
  stale_finance_balance:
    "余额或开账设置已变化，输入已保留。请载入最新版本后确认目标余额。",
  finance_refresh_required:
    "读取期间数据已变化。请刷新第一页，重新取得完整明细与每日合计。",
  finance_deleted: "该记录已永久删除，不能恢复这个 ID。",
  finance_account_referenced: "账户币种仍有有效交易引用，无法删除。",
  finance_endpoint_identity:
    "币种端点身份不可改变；请为新的币种添加新配置。",
  finance_kind_locked: "此 ID 的对象类型已锁定，不能更改类型。",
  before_finance_start: "交易日期不能早于账户币种起始日期。",
  future_finance_date: "实际交易日期不能晚于工作台时区的今天。",
  balance_overflow: "当前余额或某个历史日末余额超出范围，未保存。",
  unequal_finance_transfer: "同币种转账两端金额必须精确相等。",
  same_finance_endpoint: "转账付款与收款不能选择同一账户币种端点。",
  invalid_finance_date_range: "结束日期不能早于开始日期。",
  invalid_finance_amount_range: "金额条件无效，范围包含两端，不能倒置。",
  finance_amount_currency_required: "使用金额筛选时必须指定币种。",
  invalid_finance_currency: "不支持的币种代码。",
  invalid_finance_types: "交易类型筛选无效。",
  invalid_finance_filter: "筛选条件格式无效或超过长度限制。",
  invalid_finance_page: "分页参数无效。",
  invalid_finance_id: "记账对象身份无效。",
  invalid_finance_query: "查询参数无效。",
  invalid_finance_account: "账户名称或币种数量无效（最多 8 个币种）。",
  invalid_finance_transaction: "交易日期、时间、分类或备注格式无效。",
  invalid_finance_leg: "交易金额须为正数且最多八位有效小数。",
  invalid_finance_legs: "交易收付款端配置与类型不匹配。",
  invalid_finance_budget: "预算月份、币种或正数上限无效。",
  invalid_finance_mutation: "请求格式无效。",
  invalid_finance_adjustment: "余额调整参数无效。",
  finance_budget_exists: "该月份和币种已有预算，请刷新后编辑已有预算。",
  invalid_json:
    "字段或金额格式无效。金额最多八位有效小数，必须在规定范围内。",
  invalid_money: "金额格式无效，请输入普通十进制数字。",
  money_precision: "金额最多支持八位有效小数。",
  money_overflow: "金额超出可表示范围（-92233720368.54775808 至 92233720368.54775807）。",
  finance_endpoint_missing: "账户币种已移除或删除，请刷新后选择。",
  finance_not_found: "这项记账对象不存在或已删除。",
  network: "连接失败，保存结果尚未确认。请重试冻结的原请求。",
  invalid_write_receipt: "服务回执无法核对。请按原请求重试。",
  invalid_response: "服务器返回的响应格式无效。",
  internal_error: "服务未确认保存结果，请重试冻结的原请求。",
  sync_protocol_upgrade_required:
    "请重新载入最新页面；服务要求同步协议 16。",
  unauthorized:
    "登录已失效或接入已撤销，请重新登录。未确认操作仍保留。",
  sync_generation_mismatch:
    "服务器已切换数据库世代，请重新登录。未确认操作仍保留。",
  idempotency_key_reused: "此请求键已用于其他内容，请重新打开表单。",
  use_finance_adjustment: "余额调整必须通过专用入口编辑。",
  use_bill_commands: "周期账单必须通过专用账单命令提交。",
  finance_query_limit:
    "匹配超过十万笔，未返回部分结果；请缩小日期或筛选范围。",
  finance_category_limit: "分类数量超过 1000 个上限。",
  bill_rule_conflict: "计划已变化，输入已保留。请载入最新版本。",
  bill_account_conflict: "账户设置已变化，输入已保留。请载入最新版本重新核对。",
  bill_already_processed:
    "这一期已有处理事实，不能再次确认。请载入最新版本查看。",
  bill_period_immutable:
    "已处理账期不可改写，请通过关联交易编辑或删除实际账单。",
  bill_not_due: "未来期尚未到期，不能提前确认或跳过。",
  bill_not_found: "未找到对应周期计划。",
  bill_currency_mismatch: "实际账户币种必须与当期计划币种一致。",
  bill_deleted: "计划已删除，未处理期已取消。",
  bill_ended: "计划已结束，不能恢复或修改规则。",
  bill_period_cancelled: "该月份不再有未处理计划。",
  bill_transaction_identity_taken: "该账期对应的交易身份已被占用。",
  invalid_bill_end:
    "结束日期不能早于该版规则的首次到期日。需要立即停止时请使用结束计划。",
  invalid_bill_query: "账期查询参数无效。",
  invalid_bill_identity: "账期或计划身份无效。",
  invalid_bill_day: "每月基准日必须为 1 至 31 的整数。",
  invalid_bill_month: "账期月份无效。",
  invalid_bill_terms: "周期规则名称、日期、账户或金额无效。",
  invalid_bill_confirmation: "账期确认参数无效。",
  invalid_bill_period: "账期数据不符合业务规则。",
  invalid_bill_link: "账期与关联交易不匹配。",
  bill_query_limit:
    "查询超过 1000 个计划或十万次候选检查，请指定计划或缩小日期范围；未返回部分结果。",
  bill_plan_limit: "计划规则历史达到 256 KiB 上限，请结束此计划并创建新计划。",
  invalid_bill_revisions: "计划规则最多 256 段，请结束此计划并创建新计划。",
  invalid_date: "日期格式无效。",
  unsafe_sequence: "服务端读取序列号无效，请刷新重试。",
  invalid_sequence: "服务端同步序列号无效。",
  cancelled: "操作已取消。",
};

export const financeFailure: ErrorFactory = (
  code: string,
  status = 0,
  data?: Record<string, unknown>,
) =>
  new HubError(
    FINANCE_ERROR_MESSAGES[code] || `操作未完成：${code}`,
    code,
    status,
    data,
  );

export function financeReadMessage(error: unknown): string {
  const code = (error as Partial<HubError> | null)?.code;
  if (code === "network") return "网络连接中断。";
  if (code === "internal_error") return "服务器内部错误。";
  if (code === "invalid_response") return "服务器返回的读取响应无效。";
  return error instanceof Error ? error.message : "读取失败，请重试。";
}

export function validFinanceId(id: unknown): id is string {
  return typeof id === "string" && /^[\w-]{1,64}$/.test(id);
}

export function validateSafeSequence(n: unknown): number {
  if (typeof n !== "number" || !Number.isSafeInteger(n) || n < 0) {
    throw financeFailure("unsafe_sequence");
  }
  return n;
}

const ENTRY_KINDS = new Set([
  "account",
  "transaction",
  "budget",
  "bill_plan",
  "bill_period",
]);

function checkMoneyFields(value: unknown, fail: () => never): void {
  if (Array.isArray(value)) {
    for (const item of value) checkMoneyFields(item, fail);
    return;
  }
  if (!value || typeof value !== "object") return;
  for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
    if (k === "initial" || k === "amount" || k === "limit") {
      if (typeof v !== "string" || !parseExactMoney(v).ok) fail();
    } else {
      checkMoneyFields(v, fail);
    }
  }
}

export function validateFinance(snapshot: unknown): void {
  const fail = (): never => {
    throw new Error("财务同步快照不兼容，请重新加载最新页面。");
  };
  if (!snapshot || typeof snapshot !== "object") fail();
  const s = snapshot as Record<string, unknown>;
  if (
    typeof s.id !== "string" ||
    !validFinanceId(s.id) ||
    typeof s.kind !== "string" ||
    !ENTRY_KINDS.has(s.kind) ||
    typeof s.deleted !== "boolean" ||
    typeof s.version !== "number" ||
    !Number.isSafeInteger(s.version) ||
    s.version <= 0 ||
    s.deleted !== (s.data === null)
  ) {
    fail();
  }
  const data = s.data as Record<string, unknown> | null;
  if (data && data.type !== s.kind) fail();

  const validateTerms = (t: unknown) => {
    if (!t || typeof t !== "object") fail();
    const terms = t as Record<string, unknown>;
    if (
      (terms.kind !== "income" && terms.kind !== "expense") ||
      typeof terms.day !== "number" ||
      !Number.isInteger(terms.day) ||
      terms.day < 1 ||
      terms.day > 31 ||
      typeof terms.name !== "string" ||
      typeof terms.endpoint !== "string" ||
      typeof terms.currency !== "string" ||
      typeof terms.included_in_budget !== "boolean"
    ) {
      fail();
    }
  };

  if (data && s.kind === "bill_plan") {
    const revisions = data.revisions;
    if (
      typeof data.start_month !== "string" ||
      !isValidIsoMonth(data.start_month) ||
      !Array.isArray(revisions) ||
      !revisions.length ||
      revisions.length > 256 ||
      (revisions[0] as Record<string, unknown> | undefined)?.from_month !==
        data.start_month
    ) {
      return fail();
    }
    let prior = "";
    for (const raw of revisions) {
      if (!raw || typeof raw !== "object") return fail();
      const rev = raw as Record<string, unknown>;
      validateTerms(rev.terms);
      if (
        typeof rev.from_month !== "string" ||
        !isValidIsoMonth(rev.from_month) ||
        rev.from_month <= prior
      ) {
        return fail();
      }
      prior = rev.from_month;
    }
  }

  if (s.kind === "bill_period") {
    if (s.deleted || s.version !== 1 || !data) return fail();
    const handling = data.handling as Record<string, unknown> | undefined;
    if (
      typeof data.plan_id !== "string" ||
      typeof data.month !== "string" ||
      typeof data.due_date !== "string" ||
      !handling ||
      (handling.status !== "skipped" && handling.status !== "confirmed")
    ) {
      return fail();
    }
    validateTerms(data.terms);
    if (
      handling.status === "confirmed" &&
      (typeof handling.transaction_id !== "string" || !handling.actual)
    ) {
      return fail();
    }
  }

  if (data) checkMoneyFields(data, fail);
}

export function validateFinanceLinks(state: Map<string, SnapshotRecord>): void {
  const endpoints = new Set<string>();
  for (const [key, snapshot] of state) {
    if (key.startsWith("finance:") && snapshot.kind === "account" && !snapshot.deleted) {
      const currencies = (snapshot.data as { currencies?: { id: string }[] } | null)?.currencies ?? [];
      for (const c of currencies) endpoints.add(c.id);
    }
  }
  for (const [key, snapshot] of state) {
    if (!key.startsWith("finance:")) continue;
    if (snapshot.kind === "transaction" && !snapshot.deleted) {
      const data = snapshot.data as {
        from?: { endpoint: string } | null;
        to?: { endpoint: string } | null;
      } | null;
      for (const leg of [data?.from, data?.to]) {
        if (leg && !endpoints.has(leg.endpoint)) {
          throw new Error("本机副本的账户关联尚不完整。");
        }
      }
    }
    if (snapshot.kind !== "bill_period" || snapshot.deleted) continue;
    const data = snapshot.data as {
      plan_id: string;
      handling: { status: string; transaction_id?: string };
    } | null;
    if (!data) continue;
    if (state.get(`finance:${data.plan_id}`)?.kind !== "bill_plan") {
      throw new Error("本机副本的计划关联尚不完整。");
    }
    if (
      data.handling.status === "confirmed" &&
      state.get(`finance:${data.handling.transaction_id ?? ""}`)?.kind !==
        "transaction"
    ) {
      throw new Error("本机副本的交易关联尚不完整。");
    }
  }
}

export const financeSync: ModuleSyncSchema = {
  entities: {
    finance: (snapshot) => validateFinance(snapshot),
  },
  linkValidators: [validateFinanceLinks],
};

const FINANCE_CACHE_RE =
  /^\/finance\/(?:accounts|transactions|categories|month|bill-periods|entries\/[\w-]+|bills(?:\/[\w-]+\/periods\/\d{4}-\d{2})?)$/;

export const financeOffline: OfflinePolicy = {
  isCacheable(url, method = "GET") {
    return method === "GET" && FINANCE_CACHE_RE.test(url.pathname);
  },
  readSnapshot(own, url, deletedSnapshot) {
    const match = /^\/finance\/entries\/([\w-]+)$/.exec(url.pathname);
    if (!match?.[1]) return null;
    const snapshot = own.state.get(`finance:${match[1]}`);
    if (!snapshot) return null;
    return snapshot.deleted
      ? deletedSnapshot
      : { finance: structuredClone(snapshot) };
  },
};

const BILL_OPS = new Set([
  "create_bill",
  "edit_bill",
  "end_bill",
  "skip_bill",
  "confirm_bill",
]);

function isValidFinanceSnapshotObject(value: Record<string, unknown>): boolean {
  try {
    validateFinance(value);
    return true;
  } catch {
    return false;
  }
}

export function validFinanceReceipt(
  item: PendingWriteItem,
  data: Record<string, unknown>,
): boolean {
  const body = item.body;
  const op = body.operation as Record<string, unknown> | undefined;
  const opType = typeof op?.type === "string" ? op.type : "";
  const refSeq = data.reference_sequence;
  if (typeof refSeq !== "number" || !Number.isSafeInteger(refSeq) || refSeq < 0) {
    return false;
  }

  // Unchanged receipt (no new sequence): allowed only for adjust and end_bill.
  if (data.unchanged === true) {
    if (opType !== "adjust" && opType !== "end_bill") return false;
    return validUnchangedReceipt(data, "finance");
  }

  const expectedId = typeof body.id === "string" ? body.id : "";
  const baseVersion =
    typeof body.base_version === "number" && Number.isSafeInteger(body.base_version)
      ? body.base_version
      : -1;
  if (!expectedId || baseVersion < 0) return false;

  // Composite receipts for bill commands.
  if (BILL_OPS.has(opType)) {
    if (
      !validCompositeReceipt(
        data,
        "finance",
        expectedId,
        baseVersion,
        isValidFinanceSnapshotObject,
      )
    ) {
      return false;
    }
    const changes = data.changes as { sequence: number; finance: FinanceSnapshot }[];
    if (opType === "confirm_bill") {
      if (changes.length !== 2) return false;
      const first = changes[0]?.finance;
      const second = changes[1]?.finance;
      if (!first || !second) return false;
      if (first.kind !== "transaction" || first.deleted) return false;
      if (second.kind !== "bill_period" || second.deleted || !second.data) {
        return false;
      }
      const periodData = second.data as {
        handling?: { status?: string; transaction_id?: string };
      };
      if (
        periodData.handling?.status !== "confirmed" ||
        periodData.handling.transaction_id !== first.id
      ) {
        return false;
      }
    } else if (changes.length !== 1) {
      return false;
    }
    return true;
  }

  // Standard single-object receipt.
  if (!validVersionReceipt(data, "finance", expectedId, baseVersion)) {
    return false;
  }
  return isValidFinanceSnapshotObject(data.finance as Record<string, unknown>);
}

export function historyDirectory(
  own: SyncSession,
  sequence: number,
): { accounts: FinanceAccountSnapshot[]; categories: string[] } | null {
  if (sequence !== own.cursor) return null;
  const accounts: FinanceAccountSnapshot[] = [];
  const categories = new Set<string>();
  for (const [key, entry] of own.state) {
    if (!key.startsWith("finance:") || entry.deleted) continue;
    if (entry.kind === "account") {
      accounts.push(entry as unknown as FinanceAccountSnapshot);
    } else if (entry.kind === "transaction" && entry.data) {
      const cat = (entry.data as { category?: unknown }).category;
      if (typeof cat === "string") categories.add(cat);
    }
    if (accounts.length > 10_000 || categories.size > 1_000) return null;
  }
  accounts.sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  return { accounts, categories: [...categories].sort() };
}

export function flattenEndpoints(
  accounts: FinanceAccountSnapshot[],
): FinanceEndpointInfo[] {
  const result: FinanceEndpointInfo[] = [];
  for (const account of accounts) {
    if (account.deleted || !account.data) continue;
    for (const currency of account.data.currencies) {
      result.push({ ...currency, account });
    }
  }
  return result;
}

export function validateDateString(value: string): boolean {
  return isValidIsoDate(value);
}

export function validateMinuteString(value: string): boolean {
  return isValidMinute(value);
}
