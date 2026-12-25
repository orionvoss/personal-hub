import { ExternalLink, RotateCw, SkipForward } from "lucide-react";
import { useId, useMemo, useState, type FormEvent, type KeyboardEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import type { WriteSettlementStage } from "@/core/types";
import { entryEndpointAvailable } from "./entry-defaults";
import {
  formatExactAmount,
  isValidIsoDate,
  isValidMinute,
  parseExactMoney,
  utf8Bytes,
} from "./money";
import type {
  BillPeriodProjection,
  FinanceEndpointInfo,
  FinanceReference,
  FinanceTransactionPayload,
} from "./types";
import { BILL_STATUS_LABELS, FINANCE_KIND_LABELS } from "./validation";
import { WriteRecoveryBanner } from "./WriteRecoveryBanner";

export function BillPeriodDialog({
  period,
  reference,
  endpoints,
  offline,
  busy,
  blocked,
  isPendingWrite,
  settlementStage,
  settlementError,
  externalError,
  onClearExternalError,
  onConfirmBill,
  onSkipBill,
  onOpenLinkedTransaction,
  onReload,
  onRetryPending,
  onRetrySettlement,
  onClose,
}: {
  period: BillPeriodProjection;
  reference: FinanceReference;
  endpoints: FinanceEndpointInfo[];
  offline: boolean;
  busy: boolean;
  blocked: boolean;
  isPendingWrite: boolean;
  settlementStage: WriteSettlementStage | null;
  settlementError: string | null;
  externalError: string | null;
  onClearExternalError: () => void;
  onConfirmBill: (payload: {
    account_version: number;
    transaction: FinanceTransactionPayload;
  }) => void;
  onSkipBill: () => void;
  onOpenLinkedTransaction: (transactionId: string) => void;
  onReload: () => Promise<void>;
  onRetryPending: () => void;
  onRetrySettlement: () => void;
  onClose: () => void;
}) {
  const titleId = useId();
  const actionable = period.status === "due" || period.status === "overdue";

  const [date, setDate] = useState(reference.today);
  const [minute, setMinute] = useState("12:00");
  const [endpointId, setEndpointId] = useState(
    period.default_endpoint_valid ? period.terms.endpoint : "",
  );
  const [amount, setAmount] = useState(period.terms.amount);
  const [category, setCategory] = useState(period.terms.category);
  const [note, setNote] = useState(period.terms.note);
  const [includedInBudget, setIncludedInBudget] = useState(
    period.terms.included_in_budget,
  );
  const [localError, setLocalError] = useState<string | null>(null);
  const [endpointNotice, setEndpointNotice] = useState("");
  const [confirmSkipOpen, setConfirmSkipOpen] = useState(false);

  const sameCurrencyEndpoints = useMemo(
    () => endpoints.filter((ep) => ep.currency === period.terms.currency),
    [endpoints, period.terms.currency],
  );

  const endpointOptions = useMemo<SelectOption[]>(() => {
    const opts: SelectOption[] = [
      { value: "", label: `请选择同币种有效账户（${period.terms.currency}）` },
    ];
    for (const ep of sameCurrencyEndpoints) {
      const valid = entryEndpointAvailable(ep, date, reference.today);
      if (!valid && ep.id !== endpointId) continue;
      opts.push({
        value: ep.id,
        label: `${ep.account.data?.name ?? ""} / ${ep.currency}`,
        hint: valid ? `起始 ${ep.start_date}` : `当日不可用（起始 ${ep.start_date}）`,
      });
    }
    return opts;
  }, [sameCurrencyEndpoints, date, reference.today, endpointId, period.terms.currency]);

  const endpointText = (id: string) => {
    const found = endpoints.find((ep) => ep.id === id);
    return found ? `${found.account.data?.name ?? ""} / ${found.currency}` : id;
  };

  const clearError = () => {
    setLocalError(null);
    onClearExternalError();
  };

  const handleDateChange = (nextDate: string) => {
    clearError();
    setDate(nextDate);
    if (endpointId) {
      const ep = endpoints.find((item) => item.id === endpointId);
      if (!entryEndpointAvailable(ep, nextDate, reference.today)) {
        setEndpointId("");
        setEndpointNotice("已清空当日不可用的账户币种；已输入金额与备注保留。");
        return;
      }
    }
    setEndpointNotice("");
  };

  const handleSubmit = (event?: FormEvent) => {
    event?.preventDefault();
    if (!actionable || blocked || offline) return;
    clearError();

    if (!isValidIsoDate(date)) {
      setLocalError("请选择有效的入账日期。");
      return;
    }
    if (date > reference.today) {
      setLocalError(
        `实际交易日期不能晚于 ${reference.today}（${reference.time_zone}）。`,
      );
      return;
    }
    const ep = sameCurrencyEndpoints.find((item) => item.id === endpointId);
    if (!ep) {
      setLocalError(`请选择同币种（${period.terms.currency}）的有效账户。`);
      return;
    }
    if (date < ep.start_date) {
      setLocalError(`入账日期不能早于该账户开账起始日期（${ep.start_date}）。`);
      return;
    }
    const parsedAmount = parseExactMoney(amount.trim());
    if (!parsedAmount.ok || parsedAmount.scaled <= 0n) {
      setLocalError("实际金额须为正数且最多八位有效小数。");
      return;
    }
    if (!isValidMinute(minute)) {
      setLocalError("分钟时间格式无效，请使用 HH:MM。");
      return;
    }
    if (utf8Bytes(category) > 256) {
      setLocalError("分类最多 256 UTF-8 字节。");
      return;
    }
    if (utf8Bytes(note) > 8192) {
      setLocalError("备注最多 8192 UTF-8 字节。");
      return;
    }

    const leg = { endpoint: ep.id, amount: amount.trim() };
    onConfirmBill({
      account_version: ep.account.version,
      transaction: {
        kind: period.terms.kind,
        date,
        minute,
        from: period.terms.kind === "expense" ? leg : null,
        to: period.terms.kind === "income" ? leg : null,
        category,
        note,
        included_in_budget: period.terms.kind === "expense" && includedInBudget,
      },
    });
  };

  const handleFormKeyDown = (event: KeyboardEvent<HTMLFormElement>) => {
    if (
      event.key === "Enter" &&
      (event.ctrlKey || event.metaKey) &&
      !event.nativeEvent.isComposing
    ) {
      event.preventDefault();
      handleSubmit();
    }
  };

  const errorMessage = localError ?? externalError;
  const closeDisabled =
    (busy && !isPendingWrite && !settlementStage) || isPendingWrite;
  const handling = period.finance?.data?.handling;

  return (
    <>
      <Dialog
        open
        closeOnBackdrop={!actionable}
        onOpenChange={(open) => {
          if (!open && !closeDisabled) onClose();
        }}
        title={`${period.terms.name} · ${period.month} · ${BILL_STATUS_LABELS[period.status]}`}
        description={`原到期日 ${period.due_date} · 计划金额 ${formatExactAmount(period.terms.amount)} ${period.terms.currency} · ${endpointText(period.terms.endpoint)}`}
        titleId={titleId}
        className="w-[min(580px,calc(100vw-24px))]"
        footer={
          <div className="flex w-full flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2">
              {actionable ? (
                <>
                  <Button
                    variant="destructive"
                    size="sm"
                    disabled={blocked || offline}
                    onClick={() => setConfirmSkipOpen(true)}
                  >
                    <SkipForward />
                    <span>跳过这一期</span>
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={blocked || offline}
                    onClick={() => void onReload()}
                  >
                    <RotateCw />
                    <span>载入最新状态</span>
                  </Button>
                </>
              ) : null}
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="secondary"
                size="sm"
                disabled={closeDisabled}
                onClick={onClose}
              >
                关闭
              </Button>
              {actionable ? (
                <Button
                  type="submit"
                  form="finance-bill-period-form"
                  variant="primary"
                  size="sm"
                  disabled={blocked || offline}
                >
                  {busy ? "提交中…" : "手动确认并入账"}
                </Button>
              ) : null}
            </div>
          </div>
        }
      >
        <div className="space-y-4">
          <WriteRecoveryBanner
            compact
            isPendingWrite={isPendingWrite}
            settlementStage={settlementStage}
            settlementError={settlementError}
            busy={busy}
            offline={offline}
            onRetryPending={onRetryPending}
            onRetrySettlement={onRetrySettlement}
          />

          {actionable ? (
            <form
              id="finance-bill-period-form"
              onSubmit={handleSubmit}
              onKeyDown={handleFormKeyDown}
              className="space-y-4"
            >
              <p className="rounded-lg border border-line-subtle bg-input/50 px-3 py-2 text-xs leading-relaxed text-ink-secondary">
                以下为真实入账表单。确认将在同一事务内原子保存真实交易与账期处理事实，重复点击或网络重试不会生成第二笔。
              </p>

              {!period.default_endpoint_valid ? (
                <p
                  role="alert"
                  className="rounded-lg border border-warning/35 bg-warning-soft/80 px-3 py-2 text-xs leading-relaxed text-warning"
                >
                  原默认账户币种已失效或尚未开账。请明确选择同币种（{period.terms.currency}）的有效账户；系统不会自动替换。
                </p>
              ) : null}

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div className="space-y-1 text-xs font-medium text-ink-secondary">
                  <span>收支方向（锁定）</span>
                  <div className="flex h-9 items-center rounded-lg border border-line-subtle bg-input/40 px-3">
                    <Badge variant="accent">
                      {FINANCE_KIND_LABELS[period.terms.kind]}
                    </Badge>
                  </div>
                </div>
                <label className="space-y-1 text-xs font-medium text-ink-secondary">
                  <span>实际业务日期（最晚 {reference.today}）</span>
                  <Input
                    type="date"
                    max={reference.today}
                    value={date}
                    disabled={blocked}
                    onChange={(e) => handleDateChange(e.target.value)}
                  />
                </label>
              </div>

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="space-y-1 text-xs font-medium text-ink-secondary">
                  <span>实际金额（{period.terms.currency}）</span>
                  <Input
                    inputMode="decimal"
                    value={amount}
                    disabled={blocked}
                    onChange={(e) => {
                      clearError();
                      setAmount(e.target.value);
                    }}
                  />
                </label>
                <div className="space-y-1 text-xs font-medium text-ink-secondary">
                  <label htmlFor="period-endpoint">
                    账户币种（仅限 {period.terms.currency}）
                  </label>
                  <Select
                    id="period-endpoint"
                    value={endpointId}
                    options={endpointOptions}
                    disabled={blocked}
                    searchable
                    onValueChange={(value) => {
                      clearError();
                      setEndpointId(value);
                    }}
                  />
                </div>
              </div>

              {endpointNotice ? (
                <p className="text-xs text-warning">{endpointNotice}</p>
              ) : null}

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="space-y-1 text-xs font-medium text-ink-secondary">
                  <span>分类</span>
                  <Input
                    maxLength={256}
                    value={category}
                    disabled={blocked}
                    onChange={(e) => {
                      clearError();
                      setCategory(e.target.value);
                    }}
                  />
                </label>
                <label className="space-y-1 text-xs font-medium text-ink-secondary">
                  <span>分钟时间</span>
                  <Input
                    type="time"
                    value={minute}
                    disabled={blocked}
                    onChange={(e) => {
                      clearError();
                      setMinute(e.target.value);
                    }}
                  />
                </label>
              </div>

              <label className="block space-y-1 text-xs font-medium text-ink-secondary">
                <span>备注</span>
                <textarea
                  rows={2}
                  value={note}
                  disabled={blocked}
                  onChange={(e) => {
                    clearError();
                    setNote(e.target.value);
                  }}
                  className="w-full rounded-lg border border-line bg-input px-3 py-2 text-[13px] text-ink placeholder:text-ink-muted focus-visible:border-accent focus-visible:outline-none disabled:opacity-45"
                />
              </label>

              {period.terms.kind === "expense" ? (
                <label className="flex cursor-pointer items-center justify-between gap-2 rounded-lg border border-line-subtle bg-input/40 px-3.5 py-2.5 text-xs text-ink">
                  <span>计入当月预算</span>
                  <Switch
                    checked={includedInBudget}
                    disabled={blocked}
                    onCheckedChange={(checked) => {
                      clearError();
                      setIncludedInBudget(checked);
                    }}
                  />
                </label>
              ) : null}

              {errorMessage ? (
                <p role="alert" className="text-xs leading-relaxed text-danger">
                  {errorMessage}
                </p>
              ) : null}
            </form>
          ) : period.status === "future" ? (
            <p className="rounded-lg border border-line-subtle bg-input/50 px-4 py-3 text-xs leading-relaxed text-ink-secondary">
              未来计划仅作只读预览，到期后才能手动确认入账或跳过，禁止提前处理。
            </p>
          ) : (
            <div className="space-y-3 text-xs leading-relaxed">
              <p className="rounded-lg border border-line-subtle bg-input/50 px-3.5 py-2.5 text-ink-secondary">
                已处理事实永久保留且不可改写，这一期不会重新开放。
              </p>

              {handling?.status === "skipped" ? (
                <div className="rounded-lg border border-line bg-surface p-3.5">
                  <Badge variant="outline">已明确跳过</Badge>
                  <p className="mt-2 text-ink-muted">未产生真实交易。</p>
                </div>
              ) : handling?.status === "confirmed" ? (
                <div className="space-y-3 rounded-lg border border-line-subtle bg-input/40 p-3.5">
                  <div className="space-y-1 tabular-nums">
                    <p className="font-semibold text-ink">首次确认快照（不可改写）</p>
                    <p className="text-ink-secondary">
                      实际金额{" "}
                      {formatExactAmount(
                        (handling.actual.from ?? handling.actual.to)?.amount ?? "0",
                      )}{" "}
                      {period.terms.currency} · {handling.actual.date}{" "}
                      {handling.actual.minute}
                    </p>
                    <p className="font-mono text-[11px] break-all text-ink-muted">
                      交易 ID：{handling.transaction_id}
                    </p>
                  </div>

                  {period.transaction?.deleted ? (
                    <p className="rounded-md border border-warning/35 bg-warning-soft/75 px-3 py-2 text-warning">
                      关联真实交易已永久删除，不再贡献余额、收支或预算；原账期仍保持已确认状态。
                    </p>
                  ) : period.transaction?.data ? (
                    <div className="space-y-2 border-t border-line-subtle pt-3">
                      <p className="font-semibold text-ink">
                        当前真实交易 ·{" "}
                        {FINANCE_KIND_LABELS[period.transaction.data.kind]} ·{" "}
                        {period.transaction.data.date}{" "}
                        {period.transaction.data.minute}
                      </p>
                      {period.transaction.data.from ? (
                        <p className="text-danger tabular-nums">
                          付款{" "}
                          {formatExactAmount(
                            period.transaction.data.from.amount,
                          )}{" "}
                          · {endpointText(period.transaction.data.from.endpoint)}
                        </p>
                      ) : null}
                      {period.transaction.data.to ? (
                        <p className="text-success tabular-nums">
                          收款{" "}
                          {formatExactAmount(period.transaction.data.to.amount)}{" "}
                          · {endpointText(period.transaction.data.to.endpoint)}
                        </p>
                      ) : null}
                      <Button
                        variant="outline"
                        size="sm"
                        disabled={blocked || offline}
                        onClick={() =>
                          onOpenLinkedTransaction(handling.transaction_id)
                        }
                      >
                        <ExternalLink />
                        <span>查看 / 编辑关联真实交易</span>
                      </Button>
                    </div>
                  ) : null}
                </div>
              ) : null}
            </div>
          )}
        </div>
      </Dialog>

      <AlertDialog
        open={confirmSkipOpen}
        onOpenChange={setConfirmSkipOpen}
        title="跳过这一期账单？"
        description="跳过操作不可撤销，不会生成任何真实交易；此账期将被永久标记为「已跳过」。"
        confirmLabel="确认跳过（不能撤销）"
        destructive
        busy={busy}
        onConfirm={() => {
          setConfirmSkipOpen(false);
          onSkipBill();
        }}
      />
    </>
  );
}
