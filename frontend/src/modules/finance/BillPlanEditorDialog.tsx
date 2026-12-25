import { Ban, RotateCw, Trash2 } from "lucide-react";
import { useId, useMemo, useState, type FormEvent, type KeyboardEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import type { WriteSettlementStage } from "@/core/types";
import {
  formatExactAmount,
  isValidIsoDate,
  isValidIsoMonth,
  parseExactMoney,
  utf8Bytes,
} from "./money";
import type {
  BillKind,
  BillTerms,
  FinanceBillPlanSnapshot,
  FinanceEndpointInfo,
  FinanceReference,
} from "./types";
import { WriteRecoveryBanner } from "./WriteRecoveryBanner";

const BILL_KIND_OPTIONS: SelectOption[] = [
  { value: "expense", label: "普通支出" },
  { value: "income", label: "普通收入" },
];

export interface EditingBillPlanTarget {
  id: string;
  snapshot: FinanceBillPlanSnapshot | null;
}

export function BillPlanEditorDialog({
  target,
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
  onCreate,
  onEdit,
  onEnd,
  onDelete,
  onReload,
  onRetryPending,
  onRetrySettlement,
  onClose,
}: {
  target: EditingBillPlanTarget;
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
  onCreate: (payload: {
    start_month: string;
    terms: BillTerms;
    end_date: string | null;
  }) => void;
  onEdit: (payload: { terms: BillTerms; end_date: string | null }) => void;
  onEnd: () => void;
  onDelete: () => void;
  onReload: () => Promise<void>;
  onRetryPending: () => void;
  onRetrySettlement: () => void;
  onClose: () => void;
}) {
  const titleId = useId();
  const plan = target.snapshot?.data;
  const latestRev = plan?.revisions.at(-1);
  const latestTerms = latestRev?.terms;
  const isEnded = Boolean(plan?.ended_on);

  const [name, setName] = useState(latestTerms?.name ?? "");
  const [startMonth, setStartMonth] = useState(
    plan?.start_month ?? reference.today.slice(0, 7),
  );
  const [dayText, setDayText] = useState(String(latestTerms?.day ?? 31));
  const [kind, setKind] = useState<BillKind>(latestTerms?.kind ?? "expense");
  const [endpointId, setEndpointId] = useState(latestTerms?.endpoint ?? "");
  const [amount, setAmount] = useState(latestTerms?.amount ?? "");
  const [endDate, setEndDate] = useState(latestRev?.end_date ?? "");
  const [category, setCategory] = useState(latestTerms?.category ?? "其他");
  const [note, setNote] = useState(latestTerms?.note ?? "");
  const [includedInBudget, setIncludedInBudget] = useState(
    latestTerms?.included_in_budget ?? true,
  );
  const [localError, setLocalError] = useState<string | null>(null);
  const [confirmEndOpen, setConfirmEndOpen] = useState(false);
  const [confirmDeleteOpen, setConfirmDeleteOpen] = useState(false);
  const [confirmReloadOpen, setConfirmReloadOpen] = useState(false);

  const endpointOptions = useMemo<SelectOption[]>(() => {
    const opts: SelectOption[] = [{ value: "", label: "请选择默认账户币种" }];
    for (const ep of endpoints) {
      opts.push({
        value: ep.id,
        label: `${ep.account.data?.name ?? ""} / ${ep.currency}`,
        hint: `起始 ${ep.start_date}`,
      });
    }
    if (endpointId && !opts.some((o) => o.value === endpointId)) {
      opts.push({ value: endpointId, label: `原账户币种 · ${endpointId}` });
    }
    return opts;
  }, [endpoints, endpointId]);

  const initialSig = JSON.stringify({
    name: latestTerms?.name ?? "",
    startMonth: plan?.start_month ?? reference.today.slice(0, 7),
    dayText: String(latestTerms?.day ?? 31),
    kind: latestTerms?.kind ?? "expense",
    endpointId: latestTerms?.endpoint ?? "",
    amount: latestTerms?.amount ?? "",
    endDate: latestRev?.end_date ?? "",
    category: latestTerms?.category ?? "其他",
    note: latestTerms?.note ?? "",
    includedInBudget: latestTerms?.included_in_budget ?? true,
  });
  const isDirty =
    JSON.stringify({
      name,
      startMonth,
      dayText,
      kind,
      endpointId,
      amount,
      endDate,
      category,
      note,
      includedInBudget,
    }) !== initialSig;

  const clearError = () => {
    setLocalError(null);
    onClearExternalError();
  };

  const fieldsLocked = blocked || isEnded;

  const handleSubmit = (event?: FormEvent) => {
    event?.preventDefault();
    if (fieldsLocked || offline) return;
    clearError();

    if (!name.trim()) {
      setLocalError("请输入计划名称。");
      return;
    }
    if (utf8Bytes(name) > 256) {
      setLocalError("计划名称最多 256 UTF-8 字节。");
      return;
    }
    if (!target.snapshot && !isValidIsoMonth(startMonth)) {
      setLocalError("请选择有效的首次生效月份。");
      return;
    }
    const dayNum = Number(dayText);
    if (!/^\d+$/.test(dayText.trim()) || !Number.isInteger(dayNum) || dayNum < 1 || dayNum > 31) {
      setLocalError("每月基准日必须为 1 至 31 的整数。");
      return;
    }
    const ep = endpoints.find((item) => item.id === endpointId);
    if (!ep) {
      setLocalError("请选择有效的默认账户币种。");
      return;
    }
    const parsedAmount = parseExactMoney(amount.trim());
    if (!parsedAmount.ok || parsedAmount.scaled <= 0n) {
      setLocalError("计划金额须为正数且最多八位有效小数。");
      return;
    }
    if (endDate && !isValidIsoDate(endDate)) {
      setLocalError("可选结束日期格式无效。");
      return;
    }
    if (utf8Bytes(category) > 256) {
      setLocalError("默认分类最多 256 UTF-8 字节。");
      return;
    }
    if (utf8Bytes(note) > 8192) {
      setLocalError("默认备注最多 8192 UTF-8 字节。");
      return;
    }

    const terms: BillTerms = {
      name,
      day: dayNum,
      kind,
      currency: ep.currency,
      endpoint: ep.id,
      amount: amount.trim(),
      category,
      note,
      included_in_budget: kind === "expense" && includedInBudget,
    };

    if (target.snapshot) {
      onEdit({ terms, end_date: endDate || null });
    } else {
      onCreate({ start_month: startMonth, terms, end_date: endDate || null });
    }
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

  return (
    <>
      <Dialog
        open
        closeOnBackdrop={false}
        onOpenChange={(open) => {
          if (!open && !closeDisabled) onClose();
        }}
        title={
          target.snapshot
            ? `周期计划详情与编辑 · 版本 ${target.snapshot.version}`
            : "新建周期计划"
        }
        description={
          isEnded
            ? `此计划已于 ${plan?.ended_on} 结束。旧待处理期仍可处理，规则已锁定不可修改或恢复；删除将取消全部未处理期。`
            : "首期月份创建后固定；编辑规则自下一个自然月生效，保留全部历史规则修订记录。"
        }
        titleId={titleId}
        className="w-[min(620px,calc(100vw-24px))]"
        footer={
          <div className="flex w-full flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2">
              {target.snapshot ? (
                <>
                  {!isEnded ? (
                    <Button
                      variant="outline"
                      size="sm"
                      disabled={blocked || offline}
                      onClick={() => setConfirmEndOpen(true)}
                    >
                      <Ban />
                      <span>结束计划</span>
                    </Button>
                  ) : null}
                  <Button
                    variant="destructive"
                    size="sm"
                    disabled={blocked || offline}
                    onClick={() => setConfirmDeleteOpen(true)}
                  >
                    <Trash2 />
                    <span>删除计划</span>
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={blocked || offline}
                    onClick={() => {
                      if (!isEnded && isDirty) setConfirmReloadOpen(true);
                      else void onReload();
                    }}
                  >
                    <RotateCw />
                    <span>载入最新版本</span>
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
              {!isEnded ? (
                <Button
                  type="submit"
                  form="finance-bill-plan-form"
                  variant="primary"
                  size="sm"
                  disabled={blocked || offline}
                >
                  {busy ? "保存中…" : "保存"}
                </Button>
              ) : null}
            </div>
          </div>
        }
      >
        <form
          id="finance-bill-plan-form"
          onSubmit={handleSubmit}
          onKeyDown={handleFormKeyDown}
          className="space-y-4"
        >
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

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>计划名称</span>
              <Input
                maxLength={256}
                value={name}
                disabled={fieldsLocked}
                onChange={(e) => {
                  clearError();
                  setName(e.target.value);
                }}
              />
            </label>
            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>首次生效月份{target.snapshot ? "（已锁定）" : ""}</span>
              <Input
                type="month"
                value={startMonth}
                disabled={fieldsLocked || Boolean(target.snapshot)}
                onChange={(e) => {
                  clearError();
                  setStartMonth(e.target.value);
                }}
              />
            </label>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>每月基准日（1–31）</span>
              <Input
                type="number"
                min={1}
                max={31}
                step={1}
                value={dayText}
                disabled={fieldsLocked}
                onChange={(e) => {
                  clearError();
                  setDayText(e.target.value);
                }}
              />
            </label>
            <div className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <label htmlFor="bill-plan-kind">收支方向</label>
              <Select
                id="bill-plan-kind"
                value={kind}
                options={BILL_KIND_OPTIONS}
                disabled={fieldsLocked}
                onValueChange={(value) => {
                  clearError();
                  setKind(value as BillKind);
                }}
              />
            </div>
            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>计划金额（最多 8 位小数）</span>
              <Input
                inputMode="decimal"
                placeholder="例如 2000.00"
                value={amount}
                disabled={fieldsLocked}
                onChange={(e) => {
                  clearError();
                  setAmount(e.target.value);
                }}
              />
            </label>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <label htmlFor="bill-plan-endpoint">默认账户币种</label>
              <Select
                id="bill-plan-endpoint"
                value={endpointId}
                options={endpointOptions}
                disabled={fieldsLocked}
                searchable
                onValueChange={(value) => {
                  clearError();
                  setEndpointId(value);
                }}
              />
            </div>
            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>可选结束日期（包含当天）</span>
              <Input
                type="date"
                value={endDate}
                disabled={fieldsLocked}
                onChange={(e) => {
                  clearError();
                  setEndDate(e.target.value);
                }}
              />
            </label>
          </div>

          <label className="block space-y-1.5 text-xs font-medium text-ink-secondary">
            <span>默认分类</span>
            <Input
              maxLength={256}
              value={category}
              disabled={fieldsLocked}
              onChange={(e) => {
                clearError();
                setCategory(e.target.value);
              }}
            />
          </label>

          <label className="block space-y-1.5 text-xs font-medium text-ink-secondary">
            <span>默认备注</span>
            <textarea
              rows={2}
              value={note}
              disabled={fieldsLocked}
              onChange={(e) => {
                clearError();
                setNote(e.target.value);
              }}
              className="w-full rounded-lg border border-line bg-input px-3 py-2 text-[13px] text-ink placeholder:text-ink-muted focus-visible:border-accent focus-visible:outline-none disabled:opacity-45"
            />
          </label>

          {kind === "expense" ? (
            <label className="flex cursor-pointer items-center justify-between gap-2 rounded-lg border border-line-subtle bg-input/40 px-3.5 py-2.5 text-xs text-ink">
              <span>普通支出计入当月预算</span>
              <Switch
                checked={includedInBudget}
                disabled={fieldsLocked}
                onCheckedChange={(checked) => {
                  clearError();
                  setIncludedInBudget(checked);
                }}
              />
            </label>
          ) : null}

          {plan && plan.revisions.length > 0 ? (
            <section className="space-y-2 border-t border-line-subtle pt-3">
              <h3 className="text-xs font-semibold text-ink-secondary">
                历史规则修订记录（{plan.revisions.length}）
              </h3>
              <ul className="space-y-1.5">
                {plan.revisions.map((rev) => (
                  <li
                    key={rev.from_month}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-line-subtle bg-input/50 px-3 py-2 text-xs text-ink-secondary tabular-nums"
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      <Badge variant="outline">{rev.from_month} 起</Badge>
                      <span>每月 {rev.terms.day} 日</span>
                      <span>
                        {formatExactAmount(rev.terms.amount)} {rev.terms.currency}
                      </span>
                    </div>
                    {rev.end_date ? (
                      <span className="text-ink-muted">至 {rev.end_date}</span>
                    ) : null}
                  </li>
                ))}
              </ul>
            </section>
          ) : null}

          {errorMessage ? (
            <p role="alert" className="text-xs leading-relaxed text-danger">
              {errorMessage}
            </p>
          ) : null}
        </form>
      </Dialog>

      <AlertDialog
        open={confirmEndOpen}
        onOpenChange={setConfirmEndOpen}
        title="结束这个周期计划？"
        description="结束操作不可撤销：将保留今天及以前的待处理期，仅停止未来的周期账期。结束后规则锁定不可修改或恢复。"
        confirmLabel="确认结束计划"
        busy={busy}
        onConfirm={() => {
          setConfirmEndOpen(false);
          onEnd();
        }}
      />

      <AlertDialog
        open={confirmDeleteOpen}
        onOpenChange={setConfirmDeleteOpen}
        title="永久删除这个周期计划？"
        description="删除后无法恢复该 ID，将取消全部未处理期（含逾期）；已确认、已跳过记录与已入账的真实交易均保留。"
        confirmLabel="确认永久删除"
        destructive
        busy={busy}
        onConfirm={() => {
          setConfirmDeleteOpen(false);
          onDelete();
        }}
      />

      <AlertDialog
        open={confirmReloadOpen}
        onOpenChange={setConfirmReloadOpen}
        title="载入最新周期计划？"
        description="载入服务器最新版本将替换当前未保存的修改。确定继续吗？"
        confirmLabel="确认载入最新"
        busy={busy}
        onConfirm={() => {
          setConfirmReloadOpen(false);
          void onReload();
        }}
      />
    </>
  );
}
