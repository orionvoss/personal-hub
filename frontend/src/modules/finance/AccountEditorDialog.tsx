import { Plus, RotateCw, Trash2 } from "lucide-react";
import { useId, useMemo, useState, type FormEvent, type KeyboardEvent } from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import type { WriteSettlementStage } from "@/core/types";
import { isValidIsoDate, parseExactMoney, utf8Bytes } from "./money";
import type {
  FinanceAccountData,
  FinanceAccountSnapshot,
  FinanceCurrencyCode,
  FinanceReference,
} from "./types";
import { FINANCE_CURRENCIES } from "./validation";
import { WriteRecoveryBanner } from "./WriteRecoveryBanner";

interface CurrencyRowDraft {
  id: string;
  currency: FinanceCurrencyCode;
  initial: string;
  start_date: string;
  locked: boolean;
}

const CURRENCY_OPTIONS: SelectOption[] = FINANCE_CURRENCIES.map((code) => ({
  value: code,
  label: code,
}));

export interface EditingAccountTarget {
  id: string;
  snapshot: FinanceAccountSnapshot | null;
}

export function AccountEditorDialog({
  target,
  reference,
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
  target: EditingAccountTarget;
  reference: FinanceReference;
  offline: boolean;
  busy: boolean;
  blocked: boolean;
  isPendingWrite: boolean;
  settlementStage: WriteSettlementStage | null;
  settlementError: string | null;
  externalError: string | null;
  onClearExternalError: () => void;
  onSubmit: (data: FinanceAccountData) => void;
  onDelete: () => void;
  onReload: () => Promise<void>;
  onRetryPending: () => void;
  onRetrySettlement: () => void;
  onClose: () => void;
}) {
  const titleId = useId();
  const initialData = target.snapshot?.data;

  const initialRows = useMemo<CurrencyRowDraft[]>(() => {
    if (initialData?.currencies.length) {
      return initialData.currencies.map((c) => ({
        ...c,
        locked: true,
      }));
    }
    return [
      {
        id: crypto.randomUUID(),
        currency: "CNY",
        initial: "0",
        start_date: reference.today,
        locked: false,
      },
    ];
  }, [initialData, reference.today]);

  const [name, setName] = useState(initialData?.name ?? "");
  const [rows, setRows] = useState<CurrencyRowDraft[]>(initialRows);
  const [localError, setLocalError] = useState<string | null>(null);
  const [confirmDeleteOpen, setConfirmDeleteOpen] = useState(false);
  const [confirmReloadOpen, setConfirmReloadOpen] = useState(false);

  const initialSig = useMemo(
    () => JSON.stringify({ name: initialData?.name ?? "", rows: initialRows }),
    [initialData, initialRows],
  );
  const isDirty = JSON.stringify({ name, rows }) !== initialSig;

  const clearError = () => {
    setLocalError(null);
    onClearExternalError();
  };

  const addCurrencyRow = () => {
    if (blocked || rows.length >= 8) return;
    clearError();
    const used = new Set(rows.map((r) => r.currency));
    const nextCode =
      FINANCE_CURRENCIES.find((code) => !used.has(code)) ?? "CNY";
    setRows((prev) => [
      ...prev,
      {
        id: crypto.randomUUID(),
        currency: nextCode,
        initial: "0",
        start_date: reference.today,
        locked: false,
      },
    ]);
  };

  const updateRow = (id: string, patch: Partial<CurrencyRowDraft>) => {
    clearError();
    setRows((prev) =>
      prev.map((row) => (row.id === id ? { ...row, ...patch } : row)),
    );
  };

  const removeRow = (id: string) => {
    if (blocked || rows.length <= 1) return;
    clearError();
    setRows((prev) => prev.filter((row) => row.id !== id));
  };

  const handleSubmit = (event?: FormEvent) => {
    event?.preventDefault();
    if (blocked || offline) return;
    clearError();

    if (!name.trim()) {
      setLocalError("请输入账户名称。");
      return;
    }
    if (utf8Bytes(name) > 256) {
      setLocalError("账户名称最多 256 UTF-8 字节。");
      return;
    }
    if (rows.length < 1 || rows.length > 8) {
      setLocalError("每个账户需包含 1 至 8 个币种配置。");
      return;
    }
    const seenCodes = new Set<FinanceCurrencyCode>();
    for (const row of rows) {
      if (seenCodes.has(row.currency)) {
        setLocalError(`币种 ${row.currency} 重复，同一账户内不可重复配置。`);
        return;
      }
      seenCodes.add(row.currency);
      const parsed = parseExactMoney(row.initial.trim());
      if (!parsed.ok) {
        setLocalError(
          `${row.currency} 初始金额无效（支持负数，最多八位有效小数）。`,
        );
        return;
      }
      if (!isValidIsoDate(row.start_date)) {
        setLocalError(`${row.currency} 开账起始日期必填且须为有效日期。`);
        return;
      }
    }

    onSubmit({
      type: "account",
      name,
      currencies: rows.map((row) => ({
        id: row.id,
        currency: row.currency,
        initial: row.initial.trim(),
        start_date: row.start_date,
      })),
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
  const closeDisabled = (busy && !isPendingWrite && !settlementStage) || isPendingWrite;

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
            ? `编辑账户 · 版本 ${target.snapshot.version}`
            : "新建账户"
        }
        description="初始金额是起始日期当天所有交易之前的余额；此前余额未知。已有币种端点代码不可修改。"
        titleId={titleId}
        className="w-[min(640px,calc(100vw-24px))]"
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
                    <span>删除账户</span>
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
                form="finance-account-form"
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
          id="finance-account-form"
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

          <label className="block space-y-1.5 text-xs font-medium text-ink-secondary">
            <span>账户名称</span>
            <Input
              maxLength={256}
              placeholder="例如 招商银行储蓄卡"
              value={name}
              disabled={blocked}
              onChange={(e) => {
                clearError();
                setName(e.target.value);
              }}
            />
          </label>

          <div className="space-y-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs font-medium text-ink-secondary">
                币种端点配置（{rows.length} / 8）
              </span>
              <Button
                variant="outline"
                size="sm"
                disabled={blocked || rows.length >= 8}
                onClick={addCurrencyRow}
              >
                <Plus />
                <span>添加币种</span>
              </Button>
            </div>

            {rows.map((row) => (
              <div
                key={row.id}
                className="grid grid-cols-1 gap-2.5 rounded-lg border border-line-subtle bg-input/50 p-3 sm:grid-cols-[110px_minmax(0,1fr)_148px_auto] sm:items-end"
              >
                <div className="space-y-1 text-xs text-ink-muted">
                  <label htmlFor={`acc-code-${row.id}`}>
                    币种{row.locked ? "（锁定）" : ""}
                  </label>
                  <Select
                    id={`acc-code-${row.id}`}
                    value={row.currency}
                    options={CURRENCY_OPTIONS}
                    disabled={blocked || row.locked}
                    onValueChange={(value) =>
                      updateRow(row.id, {
                        currency: value as FinanceCurrencyCode,
                      })
                    }
                  />
                </div>
                <label className="space-y-1 text-xs text-ink-muted">
                  <span>初始金额（可负，最多 8 位小数）</span>
                  <Input
                    inputMode="decimal"
                    value={row.initial}
                    disabled={blocked}
                    onChange={(e) =>
                      updateRow(row.id, { initial: e.target.value })
                    }
                  />
                </label>
                <label className="space-y-1 text-xs text-ink-muted">
                  <span>开账起始日期</span>
                  <Input
                    type="date"
                    required
                    value={row.start_date}
                    disabled={blocked}
                    onChange={(e) =>
                      updateRow(row.id, { start_date: e.target.value })
                    }
                  />
                </label>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={`移除币种 ${row.currency}`}
                  title={
                    rows.length <= 1
                      ? "至少保留一个币种"
                      : "移除此币种配置"
                  }
                  disabled={blocked || rows.length <= 1}
                  onClick={() => removeRow(row.id)}
                  className="text-ink-muted hover:text-danger"
                >
                  <Trash2 />
                </Button>
              </div>
            ))}
            <p className="text-[11px] text-ink-muted">
              已有交易引用的币种端点不可删除；若需更改币种，请新增一个币种配置。
            </p>
          </div>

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
        title="永久删除此账户？"
        description="删除后无法恢复该 ID。若任意币种端点仍被有效交易引用，服务端将拒绝删除。"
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
        title="载入最新版本？"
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
