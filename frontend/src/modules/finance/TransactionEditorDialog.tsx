import { ChevronDown, RotateCw, Trash2 } from "lucide-react";
import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
} from "react";
import { AlertDialog } from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select, type SelectOption } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import type { WriteSettlementStage } from "@/core/types";
import { cn } from "@/lib/utils";
import {
  entryDefaults,
  entryEndpointAvailable,
} from "./entry-defaults";
import {
  compareExactMoney,
  isValidIsoDate,
  isValidMinute,
  parseExactMoney,
  utf8Bytes,
} from "./money";
import type {
  FinanceEndpointInfo,
  FinanceReference,
  FinanceTransactionData,
  FinanceTransactionSnapshot,
} from "./types";
import { WriteRecoveryBanner } from "./WriteRecoveryBanner";

type EditableKind = "expense" | "income" | "transfer";
type LegDraft = { endpoint: string; amount: string };
type KindLegs = { from: LegDraft; to: LegDraft };

const KIND_OPTIONS: SelectOption[] = [
  { value: "expense", label: "支出" },
  { value: "income", label: "收入" },
  { value: "transfer", label: "转账" },
];

const DEFAULT_CATEGORIES = ["餐饮", "交通", "购物", "居住", "工资", "其他"];

export interface EditingTransactionTarget {
  id: string;
  snapshot: FinanceTransactionSnapshot | null;
  source?: FinanceTransactionData | null;
  reused: boolean;
}

export function TransactionEditorDialog({
  target,
  generation,
  reference,
  endpoints,
  categories,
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
  target: EditingTransactionTarget;
  generation: string;
  reference: FinanceReference;
  endpoints: FinanceEndpointInfo[];
  categories: string[];
  offline: boolean;
  busy: boolean;
  blocked: boolean;
  isPendingWrite: boolean;
  settlementStage: WriteSettlementStage | null;
  settlementError: string | null;
  externalError: string | null;
  onClearExternalError: () => void;
  onSubmit: (data: FinanceTransactionData) => void;
  onDelete: () => void;
  onReload: () => Promise<void>;
  onRetryPending: () => void;
  onRetrySettlement: () => void;
  onClose: () => void;
}) {
  const titleId = useId();
  const categoryListId = useId();
  const primaryAmountRef = useRef<HTMLInputElement>(null);

  const isFresh = !target.snapshot;
  const endpointLookup = useMemo(() => {
    const map = new Map<string, FinanceEndpointInfo>();
    for (const ep of endpoints) map.set(ep.id, ep);
    return map;
  }, [endpoints]);

  const initialValues = useMemo(() => {
    if (target.snapshot?.data && target.snapshot.data.kind !== "adjustment") {
      const d = target.snapshot.data;
      return {
        kind: d.kind as EditableKind,
        date: d.date,
        minute: d.minute,
        from: { endpoint: d.from?.endpoint ?? "", amount: d.from?.amount ?? "" },
        to: { endpoint: d.to?.endpoint ?? "", amount: d.to?.amount ?? "" },
        category: d.category,
        note: d.note,
        included_in_budget: d.included_in_budget,
      };
    }
    const defaults = entryDefaults({
      generation,
      reference,
      offline,
      endpoint: (id) => endpointLookup.get(id),
      source: target.reused ? target.source : null,
    });
    return {
      kind: defaults.kind,
      date: defaults.date,
      minute: defaults.minute,
      from: defaults.from ?? { endpoint: "", amount: "" },
      to: defaults.to ?? { endpoint: "", amount: "" },
      category: defaults.category,
      note: defaults.note,
      included_in_budget: defaults.included_in_budget,
    };
  }, [target, generation, reference, offline, endpointLookup]);

  const [kind, setKind] = useState<EditableKind>(initialValues.kind);
  const [legsByKind, setLegsByKind] = useState<Partial<Record<EditableKind, KindLegs>>>({
    [initialValues.kind]: { from: initialValues.from, to: initialValues.to },
  });
  const [date, setDate] = useState(initialValues.date);
  const [minute, setMinute] = useState(initialValues.minute);
  const [category, setCategory] = useState(initialValues.category);
  const [note, setNote] = useState(initialValues.note);
  const [includedInBudget, setIncludedInBudget] = useState(
    initialValues.included_in_budget,
  );
  const [optionsOpen, setOptionsOpen] = useState(
    Boolean(
      initialValues.note ||
        (initialValues.kind === "expense" && !initialValues.included_in_budget),
    ),
  );
  const [endpointNotice, setEndpointNotice] = useState("");
  const [localError, setLocalError] = useState<string | null>(null);
  const [confirmDeleteOpen, setConfirmDeleteOpen] = useState(false);
  const [confirmReloadOpen, setConfirmReloadOpen] = useState(false);

  const currentLegs: KindLegs = legsByKind[kind] ?? {
    from: { endpoint: "", amount: "" },
    to: { endpoint: "", amount: "" },
  };

  const initialSignature = useMemo(
    () =>
      JSON.stringify({
        kind: initialValues.kind,
        from: initialValues.from,
        to: initialValues.to,
        date: initialValues.date,
        minute: initialValues.minute,
        category: initialValues.category,
        note: initialValues.note,
        included_in_budget: initialValues.included_in_budget,
      }),
    [initialValues],
  );

  const currentSignature = JSON.stringify({
    kind,
    from: currentLegs.from,
    to: currentLegs.to,
    date,
    minute,
    category,
    note,
    included_in_budget: includedInBudget,
  });

  const isDirty = currentSignature !== initialSignature;

  useEffect(() => {
    if (isFresh) {
      queueMicrotask(() => primaryAmountRef.current?.focus());
    }
  }, [isFresh]);

  const endpointOptions = useMemo<SelectOption[]>(() => {
    const opts: SelectOption[] = [{ value: "", label: "请选择账户币种" }];
    for (const ep of endpoints) {
      opts.push({
        value: ep.id,
        label: `${ep.account.data?.name ?? ""} / ${ep.currency}`,
        hint: `起始 ${ep.start_date}`,
      });
    }
    for (const selected of [currentLegs.from.endpoint, currentLegs.to.endpoint]) {
      if (selected && !opts.some((o) => o.value === selected)) {
        opts.push({ value: selected, label: `原账户币种 · ${selected}` });
      }
    }
    return opts;
  }, [endpoints, currentLegs.from.endpoint, currentLegs.to.endpoint]);

  const suggestedCategories = useMemo(
    () => [...new Set([...categories, ...DEFAULT_CATEGORIES])].filter(Boolean),
    [categories],
  );

  const clearError = () => {
    setLocalError(null);
    onClearExternalError();
  };

  const checkEndpointsForDate = (
    nextDate: string,
    legs: KindLegs,
  ): { legs: KindLegs; cleared: boolean } => {
    let cleared = false;
    let nextFrom = legs.from;
    let nextTo = legs.to;
    if (
      nextFrom.endpoint &&
      !entryEndpointAvailable(
        endpointLookup.get(nextFrom.endpoint),
        nextDate,
        reference.today,
      )
    ) {
      nextFrom = { ...nextFrom, endpoint: "" };
      cleared = true;
    }
    if (
      nextTo.endpoint &&
      !entryEndpointAvailable(
        endpointLookup.get(nextTo.endpoint),
        nextDate,
        reference.today,
      )
    ) {
      nextTo = { ...nextTo, endpoint: "" };
      cleared = true;
    }
    return { legs: { from: nextFrom, to: nextTo }, cleared };
  };

  const applyEndpointNotice = (cleared: boolean) => {
    setEndpointNotice(
      cleared
        ? "已清空当日不可用的账户币种。已输入金额和备注保留，请核对日期并重新选择账户。"
        : "",
    );
  };

  const handleKindChange = (nextRaw: string) => {
    const nextKind = nextRaw as EditableKind;
    if (nextKind === kind) return;
    clearError();
    setKind(nextKind);
    const base =
      legsByKind[nextKind] ??
      (() => {
        const defaults = entryDefaults({
          generation,
          reference,
          offline,
          endpoint: (id) => endpointLookup.get(id),
          selectedDate: date,
          kind: nextKind,
        });
        return {
          from: defaults.from ?? { endpoint: "", amount: "" },
          to: defaults.to ?? { endpoint: "", amount: "" },
        };
      })();
    const { legs: checked, cleared } = checkEndpointsForDate(date, base);
    setLegsByKind((prev) => ({ ...prev, [nextKind]: checked }));
    applyEndpointNotice(cleared);
    if (isFresh) {
      queueMicrotask(() => primaryAmountRef.current?.focus());
    }
  };

  const handleDateChange = (nextDate: string) => {
    clearError();
    setDate(nextDate);
    const { legs: checked, cleared } = checkEndpointsForDate(
      nextDate,
      legsByKind[kind] ?? currentLegs,
    );
    setLegsByKind((prev) => ({ ...prev, [kind]: checked }));
    applyEndpointNotice(cleared);
  };

  const updateLeg = (side: "from" | "to", patch: Partial<LegDraft>) => {
    clearError();
    setLegsByKind((prev) => {
      const base = prev[kind] ?? currentLegs;
      return {
        ...prev,
        [kind]: {
          ...base,
          [side]: { ...base[side], ...patch },
        },
      };
    });
  };

  const validateAndSubmit = (event?: FormEvent) => {
    event?.preventDefault();
    if (blocked || offline) return;
    clearError();

    if (!isValidIsoDate(date)) {
      setLocalError("请选择有效的业务日期。");
      return;
    }
    if (date > reference.today) {
      setLocalError(
        `实际交易日期不能晚于 ${reference.today}（${reference.time_zone}）。`,
      );
      return;
    }
    if (!isValidMinute(minute)) {
      setOptionsOpen(true);
      setLocalError("分钟时间格式无效，请使用 HH:MM。");
      return;
    }
    if (utf8Bytes(category) > 256) {
      setLocalError("分类最多 256 UTF-8 字节。");
      return;
    }
    if (utf8Bytes(note) > 8192) {
      setOptionsOpen(true);
      setLocalError("备注最多 8192 UTF-8 字节。");
      return;
    }

    const needsFrom = kind !== "income";
    const needsTo = kind !== "expense";

    if (needsFrom) {
      const ep = endpointLookup.get(currentLegs.from.endpoint);
      if (!ep) {
        setLocalError("请选择付款账户币种。");
        return;
      }
      if (date < ep.start_date) {
        setLocalError(`交易日期不能早于付款账户开账起始日期（${ep.start_date}）。`);
        return;
      }
      const parsed = parseExactMoney(currentLegs.from.amount.trim());
      if (!parsed.ok || parsed.scaled <= 0n) {
        setLocalError("付款金额须为正数且最多八位有效小数。");
        return;
      }
    }

    if (needsTo) {
      const ep = endpointLookup.get(currentLegs.to.endpoint);
      if (!ep) {
        setLocalError("请选择收款账户币种。");
        return;
      }
      if (date < ep.start_date) {
        setLocalError(`交易日期不能早于收款账户开账起始日期（${ep.start_date}）。`);
        return;
      }
      const parsed = parseExactMoney(currentLegs.to.amount.trim());
      if (!parsed.ok || parsed.scaled <= 0n) {
        setLocalError("收款金额须为正数且最多八位有效小数。");
        return;
      }
    }

    if (kind === "transfer") {
      if (currentLegs.from.endpoint === currentLegs.to.endpoint) {
        setLocalError("转账付款与收款不能选择同一账户币种端点。");
        return;
      }
      const fromEp = endpointLookup.get(currentLegs.from.endpoint);
      const toEp = endpointLookup.get(currentLegs.to.endpoint);
      if (fromEp && toEp && fromEp.currency === toEp.currency) {
        const cmp = compareExactMoney(
          currentLegs.from.amount.trim(),
          currentLegs.to.amount.trim(),
        );
        if (cmp !== 0) {
          setLocalError("同币种转账两端金额必须精确相等。");
          return;
        }
      }
    }

    onSubmit({
      type: "transaction",
      kind,
      date,
      minute,
      from: needsFrom
        ? {
            endpoint: currentLegs.from.endpoint,
            amount: currentLegs.from.amount.trim(),
          }
        : null,
      to: needsTo
        ? {
            endpoint: currentLegs.to.endpoint,
            amount: currentLegs.to.amount.trim(),
          }
        : null,
      category,
      note,
      included_in_budget: kind === "expense" && includedInBudget,
    });
  };

  const handleFormKeyDown = (event: KeyboardEvent<HTMLFormElement>) => {
    if (
      event.key === "Enter" &&
      (event.ctrlKey || event.metaKey) &&
      !event.nativeEvent.isComposing
    ) {
      event.preventDefault();
      validateAndSubmit();
    }
  };

  const title = target.reused
    ? "再记一笔 · 请核对后保存"
    : target.snapshot
      ? `编辑账单 · 版本 ${target.snapshot.version}`
      : "记一笔";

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
        title={title}
        description={
          target.reused
            ? "仅复用收支/转账类型、可用账户币种、分类与预算设置；金额与备注已清空。"
            : isFresh
              ? `账户币种沿用同类型上次成功录入；业务日期默认参考今日 ${reference.today}。`
              : `核对金额、账户与业务日期后保存；支持 Ctrl/Cmd + Enter 提交。`
        }
        titleId={titleId}
        className="w-[min(600px,calc(100vw-24px))]"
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
                form="finance-tx-form"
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
          id="finance-tx-form"
          onSubmit={validateAndSubmit}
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
            <div className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <label htmlFor="tx-kind">交易类型</label>
              <Select
                id="tx-kind"
                value={kind}
                options={KIND_OPTIONS}
                disabled={blocked}
                onValueChange={handleKindChange}
              />
            </div>

            <label className="space-y-1.5 text-xs font-medium text-ink-secondary">
              <span>业务日期（最晚 {reference.today}）</span>
              <Input
                type="date"
                max={reference.today}
                value={date}
                disabled={blocked}
                onChange={(e) => handleDateChange(e.target.value)}
              />
            </label>
          </div>

          <div
            className={cn(
              "grid grid-cols-1 gap-3",
              kind === "transfer" && "sm:grid-cols-2",
            )}
          >
            {kind !== "income" ? (
              <div className="space-y-2.5 rounded-lg border border-line-subtle bg-input/50 p-3">
                <p className="text-xs font-medium text-ink-secondary">付款端</p>
                <label className="block space-y-1 text-xs text-ink-muted">
                  <span>付款实际金额（最多 8 位小数）</span>
                  <Input
                    ref={primaryAmountRef}
                    inputMode="decimal"
                    placeholder="例如 28.50"
                    value={currentLegs.from.amount}
                    disabled={blocked}
                    onChange={(e) => updateLeg("from", { amount: e.target.value })}
                  />
                </label>
                <div className="space-y-1 text-xs text-ink-muted">
                  <label htmlFor="tx-from-endpoint">付款账户币种</label>
                  <Select
                    id="tx-from-endpoint"
                    value={currentLegs.from.endpoint}
                    options={endpointOptions}
                    disabled={blocked}
                    searchable
                    onValueChange={(value) => updateLeg("from", { endpoint: value })}
                  />
                </div>
              </div>
            ) : null}

            {kind !== "expense" ? (
              <div className="space-y-2.5 rounded-lg border border-line-subtle bg-input/50 p-3">
                <p className="text-xs font-medium text-ink-secondary">收款端</p>
                <label className="block space-y-1 text-xs text-ink-muted">
                  <span>收款实际金额（最多 8 位小数）</span>
                  <Input
                    ref={kind === "income" ? primaryAmountRef : undefined}
                    inputMode="decimal"
                    placeholder="例如 1000.00"
                    value={currentLegs.to.amount}
                    disabled={blocked}
                    onChange={(e) => updateLeg("to", { amount: e.target.value })}
                  />
                </label>
                <div className="space-y-1 text-xs text-ink-muted">
                  <label htmlFor="tx-to-endpoint">收款账户币种</label>
                  <Select
                    id="tx-to-endpoint"
                    value={currentLegs.to.endpoint}
                    options={endpointOptions}
                    disabled={blocked}
                    searchable
                    onValueChange={(value) => updateLeg("to", { endpoint: value })}
                  />
                </div>
              </div>
            ) : null}
          </div>

          {kind === "transfer" ? (
            <p className="text-xs text-ink-muted">
              同币种转账要求两端金额精确相等；跨币种转账允许两端分别填写实际金额。
            </p>
          ) : null}

          {endpointNotice ? (
            <p
              role="status"
              className="rounded-lg border border-warning/30 bg-warning-soft/70 px-3 py-2 text-xs text-warning"
            >
              {endpointNotice}
            </p>
          ) : null}

          <label className="block space-y-1.5 text-xs font-medium text-ink-secondary">
            <span>分类（建议或自定义）</span>
            <Input
              list={categoryListId}
              maxLength={256}
              value={category}
              disabled={blocked}
              onChange={(e) => {
                clearError();
                setCategory(e.target.value);
              }}
            />
            <datalist id={categoryListId}>
              {suggestedCategories.map((c) => (
                <option key={c} value={c} />
              ))}
            </datalist>
          </label>

          <div className="rounded-lg border border-line-subtle bg-input/40">
            <button
              type="button"
              aria-expanded={optionsOpen}
              onClick={() => setOptionsOpen((prev) => !prev)}
              className="flex w-full cursor-pointer items-center justify-between px-3.5 py-2.5 text-xs font-medium text-ink-secondary hover:text-ink"
            >
              <span>
                {kind === "expense" ? "时间、备注与预算设置" : "时间与备注"}
              </span>
              <ChevronDown
                className={cn(
                  "size-3.5 transition-transform",
                  optionsOpen && "rotate-180",
                )}
              />
            </button>
            {optionsOpen ? (
              <div className="space-y-3 border-t border-line-subtle px-3.5 py-3">
                <label className="block space-y-1 text-xs font-medium text-ink-secondary">
                  <span>分钟时间（与业务日期分开）</span>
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
                <label className="block space-y-1 text-xs font-medium text-ink-secondary">
                  <span>备注</span>
                  <textarea
                    rows={3}
                    value={note}
                    disabled={blocked}
                    onChange={(e) => {
                      clearError();
                      setNote(e.target.value);
                    }}
                    className="w-full rounded-lg border border-line bg-input px-3 py-2 text-[13px] text-ink placeholder:text-ink-muted focus-visible:border-accent focus-visible:outline-none disabled:opacity-45"
                  />
                </label>
                {kind === "expense" ? (
                  <label className="flex cursor-pointer items-center justify-between gap-2 text-xs text-ink">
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
              </div>
            ) : null}
          </div>

          <p className="text-[11px] text-ink-muted">
            Ctrl/Cmd + Enter 保存；Tab 移到下一项。
            {offline && !date ? " 离线参考日期已过期，请明确填写业务日期。" : ""}
          </p>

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
        title="永久删除这笔账单？"
        description="删除后无法恢复该 ID，对应余额、收支与预算贡献将被撤销。"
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
