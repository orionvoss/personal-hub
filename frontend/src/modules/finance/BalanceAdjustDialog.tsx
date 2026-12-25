import { RotateCw, Trash2 } from "lucide-react";
import { useId, useMemo, useState, type FormEvent, type KeyboardEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import type { WriteSettlementStage } from "@/core/types";
import {
  compareExactMoney,
  formatExactAmount,
  isValidIsoDate,
  isValidMinute,
  parseExactMoney,
  utf8Bytes,
} from "./money";
import type {
  FinanceEndpointInfo,
  FinanceReference,
  FinanceTransactionSnapshot,
} from "./types";
import { WriteRecoveryBanner } from "./WriteRecoveryBanner";

export interface AdjustBalanceState {
  endpointId: string;
  endpointLabel: string;
  currency: string;
  startDate: string;
  accountVersion: number;
  expectedBalance: string;
}

export interface EditingAdjustTarget {
  id: string;
  snapshot: FinanceTransactionSnapshot | null;
  balance: AdjustBalanceState;
}

export function BalanceAdjustDialog({
  target,
  reference,
  endpoints,
  offline,
  busy,
  switching,
  blocked,
  isPendingWrite,
  settlementStage,
  settlementError,
  externalError,
  onClearExternalError,
  onSwitchEndpoint,
  onSubmit,
  onDelete,
  onReload,
  onRetryPending,
  onRetrySettlement,
  onClose,
}: {
  target: EditingAdjustTarget;
  reference: FinanceReference;
  endpoints: FinanceEndpointInfo[];
  offline: boolean;
  busy: boolean;
  switching: boolean;
  blocked: boolean;
  isPendingWrite: boolean;
  settlementStage: WriteSettlementStage | null;
  settlementError: string | null;
  externalError: string | null;
  onClearExternalError: () => void;
  onSwitchEndpoint: (endpointId: string) => Promise<void>;
  onSubmit: (payload: {
    endpoint: string;
    account_version: number;
    expected_balance: string;
    target_balance: string;
    date: string;
    minute: string;
    note: string;
  }) => void;
  onDelete: () => void;
  onReload: () => Promise<void>;
  onRetryPending: () => void;
  onRetrySettlement: () => void;
  onClose: () => void;
}) {
  const titleId = useId();
  const [targetBalance, setTargetBalance] = useState(
    target.balance.expectedBalance,
  );
  const [date, setDate] = useState(
    target.snapshot?.data?.date ?? reference.today,
  );
  const [minute, setMinute] = useState(
    target.snapshot?.data?.minute ?? "12:00",
  );
  const [note, setNote] = useState(target.snapshot?.data?.note ?? "");
  const [localError, setLocalError] = useState<string | null>(null);
  const [confirmDeleteOpen, setConfirmDeleteOpen] = useState(false);
  const [confirmReloadOpen, setConfirmReloadOpen] = useState(false);
  const [lastBalanceKey, setLastBalanceKey] = useState(
    `${target.balance.endpointId}:${target.balance.accountVersion}:${target.balance.expectedBalance}`,
  );

  const currentBalanceKey = `${target.balance.endpointId}:${target.balance.accountVersion}:${target.balance.expectedBalance}`;
  if (currentBalanceKey !== lastBalanceKey) {
    setLastBalanceKey(currentBalanceKey);
    setTargetBalance(target.balance.expectedBalance);
  }

  const endpointOptions = useMemo<SelectOption[]>(() => {
    const opts: SelectOption[] = endpoints.map((ep) => ({
      value: ep.id,
      label: `${ep.account.data?.name ?? ""} / ${ep.currency}`,
      hint: `起始 ${ep.start_date}`,
    }));
    if (!opts.some((o) => o.value === target.balance.endpointId)) {
      opts.unshift({
        value: target.balance.endpointId,
        label: target.balance.endpointLabel,
      });
    }
    return opts;
  }, [endpoints, target.balance.endpointId, target.balance.endpointLabel]);

  const isDirty =
    targetBalance !== target.balance.expectedBalance ||
    date !== (target.snapshot?.data?.date ?? reference.today) ||
    minute !== (target.snapshot?.data?.minute ?? "12:00") ||
    note !== (target.snapshot?.data?.note ?? "");

  const isUnchangedTarget =
    compareExactMoney(targetBalance.trim(), target.balance.expectedBalance) === 0;

  const clearError = () => {
    setLocalError(null);
    onClearExternalError();
  };

  const handleSubmit = (event?: FormEvent) => {
    event?.preventDefault();
    if (blocked || switching || offline) return;
    clearError();

    const parsed = parseExactMoney(targetBalance.trim());
    if (!parsed.ok) {
      setLocalError("目标余额格式无效（支持负数，最多八位有效小数）。");
      return;
    }
    if (!isValidIsoDate(date)) {
      setLocalError("请选择有效的业务日期。");
      return;
    }
    if (date > reference.today) {
      setLocalError(
        `实际业务日期不能晚于 ${reference.today}（${reference.time_zone}）。`,
      );
      return;
    }
    if (date < target.balance.startDate) {
      setLocalError(
        `业务日期不能早于该币种开账起始日期（${target.balance.startDate}）。`,
      );
      return;
    }
    if (!isValidMinute(minute)) {
      setLocalError("分钟时间格式无效，请使用 HH:MM。");
      return;
    }
    if (utf8Bytes(note) > 8192) {
      setLocalError("备注最多 8192 UTF-8 字节。");
      return;
    }

    onSubmit({
      endpoint: target.balance.endpointId,
      account_version: target.balance.accountVersion,
      expected_balance: target.balance.expectedBalance,
      target_balance: targetBalance.trim(),
      date,
      minute,
      note,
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
        title={`专用余额调整 · ${target.balance.endpointLabel}`}
        description="按预期原余额与目标余额原子提交差额。余额调整不计入收入、支出与预算。"
        titleId={titleId}
        className="w-[min(520px,calc(100vw-24px))]"
        footer={
          <div className="flex w-full flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2">
              {target.snapshot ? (
                <Button
                  variant="destructive"
                  size="sm"
                  disabled={blocked || switching || offline}
                  onClick={() => setConfirmDeleteOpen(true)}
                >
                  <Trash2 />
                  <span>删除</span>
                </Button>
              ) : null}
              <Button
                variant="outline"
                size="sm"
                disabled={blocked || switching || offline}
                onClick={() => {
                  if (isDirty) setConfirmReloadOpen(true);
                  else void onReload();
                }}
              >
                <RotateCw />
                <span>载入最新版本</span>
              </Button>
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
                form="finance-adjust-form"
                variant="primary"
                size="sm"
                disabled={blocked || switching || offline}
              >
                {busy ? "保存中…" : "保存"}
              </Button>
            </div>
          </div>
        }
      >
        <form
          id="finance-adjust-form"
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

          <div className="space-y-1.5 text-xs font-medium text-ink-secondary">
            <label htmlFor="adjust-endpoint">
              调整账户币种（更换后重新拉取最新余额与账户版本）
            </label>
            <Select
              id="adjust-endpoint"
              value={target.balance.endpointId}
              options={endpointOptions}
              disabled={blocked || switching}
              searchable
              onValueChange={(nextId) => {
                if (nextId === target.balance.endpointId) return;
                clearError();
                void onSwitchEndpoint(nextId);
              }}
            />
          </div>

          <div className="rounded-lg border border-line-subtle bg-input/60 px-3.5 py-2.5 text-xs leading-relaxed text-ink-secondary tabular-nums">
            <p>
              当前基准精确余额：
              <strong className="ml-1 text-sm text-ink">
                {formatExactAmount(target.balance.expectedBalance)}{" "}
                {target.balance.currency}
              </strong>
            </p>
            <p className="mt-1 text-ink-muted">
              账户版本 v{target.balance.accountVersion} · 开账起始{" "}
              {target.balance.startDate}。余额调整仅记录漏记补记差额，不计入收入、支出与预算。
            </p>
          </div>

          <label className="block space-y-1.5 text-xs font-medium text-ink-secondary">
            <span>目标余额（可负，最多 8 位小数）</span>
            <Input
              inputMode="decimal"
              value={targetBalance}
              disabled={blocked || switching}
              onChange={(e) => {
                clearError();
                setTargetBalance(e.target.value);
              }}
            />
          </label>

          {isUnchangedTarget && !target.snapshot ? (
            <p
              role="status"
              className="rounded-lg border border-accent/25 bg-accent-soft/60 px-3 py-2 text-xs text-[#cfd6ff]"
            >
              目标余额与当前精确余额一致；提交后服务端将返回「未改动（无新序列号）」回执，不产生新流水。
            </p>
          ) : null}

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>业务日期（最晚 {reference.today}）</span>
              <Input
                type="date"
                max={reference.today}
                value={date}
                disabled={blocked || switching}
                onChange={(e) => {
                  clearError();
                  setDate(e.target.value);
                }}
              />
            </label>
            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>分钟时间</span>
              <Input
                type="time"
                value={minute}
                disabled={blocked || switching}
                onChange={(e) => {
                  clearError();
                  setMinute(e.target.value);
                }}
              />
            </label>
          </div>

          <label className="block space-y-1.5 text-xs font-medium text-ink-secondary">
            <span>备注</span>
            <textarea
              rows={2}
              value={note}
              disabled={blocked || switching}
              onChange={(e) => {
                clearError();
                setNote(e.target.value);
              }}
              className="w-full rounded-lg border border-line bg-input px-3 py-2 text-[13px] text-ink placeholder:text-ink-muted focus-visible:border-accent focus-visible:outline-none disabled:opacity-45"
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
        title="永久删除这条余额调整？"
        description="删除后无法恢复该 ID，原差额贡献将被撤销。"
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
        title="载入最新余额？"
        description="载入服务器最新账户版本和精确余额将替换当前未保存的修改。确定继续吗？"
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
