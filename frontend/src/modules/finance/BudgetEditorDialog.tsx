import { RotateCw, Trash2 } from "lucide-react";
import { useId, useMemo, useState, type FormEvent, type KeyboardEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import type { WriteSettlementStage } from "@/core/types";
import { parseExactMoney } from "./money";
import type {
  FinanceBudgetData,
  FinanceBudgetSnapshot,
  FinanceCurrencyCode,
} from "./types";
import { WriteRecoveryBanner } from "./WriteRecoveryBanner";

export interface EditingBudgetTarget {
  id: string;
  month: string;
  currency: FinanceCurrencyCode;
  availableCurrencies: FinanceCurrencyCode[];
  snapshot: FinanceBudgetSnapshot | null;
}

export function BudgetEditorDialog({
  target,
  offline,
  busy,
  blocked,
  isPendingWrite,
  settlementStage,
  settlementError,
  externalError,
  onClearExternalError,
  onSubmit,
  onDelete,
  onReload,
  onRetryPending,
  onRetrySettlement,
  onClose,
}: {
  target: EditingBudgetTarget;
  offline: boolean;
  busy: boolean;
  blocked: boolean;
  isPendingWrite: boolean;
  settlementStage: WriteSettlementStage | null;
  settlementError: string | null;
  externalError: string | null;
  onClearExternalError: () => void;
  onSubmit: (data: FinanceBudgetData) => void;
  onDelete: () => void;
  onReload: () => Promise<void>;
  onRetryPending: () => void;
  onRetrySettlement: () => void;
  onClose: () => void;
}) {
  const titleId = useId();
  const isNew = !target.snapshot;
  const selectable = isNew && target.availableCurrencies.length > 0;
  const [currency, setCurrency] = useState<FinanceCurrencyCode>(target.currency);
  const [limit, setLimit] = useState(target.snapshot?.data?.limit ?? "");
  const [localError, setLocalError] = useState<string | null>(null);
  const [confirmDeleteOpen, setConfirmDeleteOpen] = useState(false);
  const [confirmReloadOpen, setConfirmReloadOpen] = useState(false);

  const currencyOptions = useMemo<SelectOption[]>(
    () =>
      target.availableCurrencies.map((code) => ({
        value: code,
        label: code,
      })),
    [target.availableCurrencies],
  );

  const isDirty =
    limit !== (target.snapshot?.data?.limit ?? "") ||
    currency !== target.currency;

  const clearError = () => {
    setLocalError(null);
    onClearExternalError();
  };

  const handleSubmit = (event?: FormEvent) => {
    event?.preventDefault();
    if (blocked || offline) return;
    clearError();
    const parsed = parseExactMoney(limit.trim());
    if (!parsed.ok || parsed.scaled <= 0n) {
      setLocalError("预算上限须为正数且最多八位有效小数。");
      return;
    }
    onSubmit({
      type: "budget",
      month: target.month,
      currency,
      limit: limit.trim(),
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

  return (
    <>
      <Dialog
        open
        closeOnBackdrop={false}
        onOpenChange={(open) => {
          if (!open && !closeDisabled) onClose();
        }}
        title={
          isNew
            ? `新建预算 · ${target.month}${selectable ? "" : ` / ${currency}`}`
            : `编辑预算 · ${target.month} / ${currency}`
        }
        description="按月按币种设置正数精确支出上限；仅开启「计入预算」的普通支出消耗预算。"
        titleId={titleId}
        className="w-[min(460px,calc(100vw-24px))]"
        footer={
          <div className="flex w-full flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2">
              {target.snapshot ? (
                <>
                  <Button
                    variant="destructive"
                    size="sm"
                    disabled={blocked || offline}
                    onClick={() => setConfirmDeleteOpen(true)}
                  >
                    <Trash2 />
                    <span>删除</span>
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={blocked || offline}
                    onClick={() => {
                      if (isDirty) setConfirmReloadOpen(true);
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
              <Button
                type="submit"
                form="finance-budget-form"
                variant="primary"
                size="sm"
                disabled={blocked || offline}
              >
                {busy ? "保存中…" : "保存"}
              </Button>
            </div>
          </div>
        }
      >
        <form
          id="finance-budget-form"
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

          {selectable ? (
            <div className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <label htmlFor="budget-currency">
                币种（仅列出该月尚未设置预算的币种）
              </label>
              <Select
                id="budget-currency"
                value={currency}
                options={currencyOptions}
                disabled={blocked}
                onValueChange={(value) => {
                  clearError();
                  setCurrency(value as FinanceCurrencyCode);
                }}
              />
            </div>
          ) : null}

          <label className="block space-y-1.5 text-xs font-medium text-ink-secondary">
            <span>正数上限（最多 8 位小数）</span>
            <Input
              inputMode="decimal"
              placeholder="例如 5000.00"
              value={limit}
              disabled={blocked}
              onChange={(e) => {
                clearError();
                setLimit(e.target.value);
              }}
            />
          </label>

          {errorMessage ? (
            <p role="alert" className="text-xs leading-relaxed text-danger">
              {errorMessage}
            </p>
          ) : null}
        </form>
      </Dialog>

      <AlertDialog
        open={confirmDeleteOpen}
        onOpenChange={setConfirmDeleteOpen}
        title="永久删除此月预算？"
        description="删除后无法恢复该 ID，本月收支流水不受影响。"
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
        title="载入最新预算？"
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
