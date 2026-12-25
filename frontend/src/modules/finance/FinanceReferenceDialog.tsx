import { useId } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { formatExactAmount } from "./money";
import type {
  BillTerms,
  ExactAmount,
  FinanceEndpointInfo,
  FinanceSnapshot,
  FinanceTransactionData,
  FinanceTransactionPayload,
} from "./types";
import { FINANCE_KIND_LABELS } from "./validation";

const KIND_TITLES: Record<FinanceSnapshot["kind"], string> = {
  account: "账户",
  transaction: "交易流水",
  budget: "月度预算",
  bill_plan: "周期计划",
  bill_period: "账期记录",
};

export function FinanceReferenceDialog({
  open,
  snapshot,
  balances,
  endpoints,
  error,
  loading,
  offline,
  onClose,
}: {
  open: boolean;
  snapshot: FinanceSnapshot | null;
  balances?: Record<string, ExactAmount | null>;
  endpoints: FinanceEndpointInfo[];
  error: string | null;
  loading: boolean;
  offline: boolean;
  onClose: () => void;
}) {
  const titleId = useId();
  const endpointText = (id: string) => {
    const found = endpoints.find((ep) => ep.id === id);
    return found ? `${found.account.data?.name ?? ""} / ${found.currency}` : id;
  };

  const renderTransaction = (t: FinanceTransactionData | FinanceTransactionPayload) => (
    <dl className="space-y-2 rounded-lg border border-line-subtle bg-input/50 p-3.5 text-xs tabular-nums">
      <div className="flex flex-wrap items-center gap-2">
        <Badge variant="accent">{FINANCE_KIND_LABELS[t.kind]}</Badge>
        <span className="text-ink-secondary">
          {t.date} {t.minute}
        </span>
      </div>
      {t.from ? (
        <p className="text-danger">
          付款：{endpointText(t.from.endpoint)} · −{formatExactAmount(t.from.amount)}
        </p>
      ) : null}
      {t.to ? (
        <p className="text-success">
          收款：{endpointText(t.to.endpoint)} · +{formatExactAmount(t.to.amount)}
        </p>
      ) : null}
      <p className="text-ink-secondary">分类：{t.category || "未分类"}</p>
      {t.kind === "expense" ? (
        <p className="text-ink-secondary">
          计入预算：{t.included_in_budget ? "是" : "否"}
        </p>
      ) : null}
      <p className="whitespace-pre-wrap break-words text-ink-muted">
        备注：{t.note || "无"}
      </p>
    </dl>
  );

  const renderTerms = (t: BillTerms) => (
    <div className="space-y-1 text-xs text-ink-secondary tabular-nums">
      <p className="font-medium text-ink">
        {t.name} · {FINANCE_KIND_LABELS[t.kind]}
      </p>
      <p>
        计划金额：{t.currency} {formatExactAmount(t.amount)} · 每月 {t.day} 日
      </p>
      <p>账户：{endpointText(t.endpoint)}</p>
      <p>分类：{t.category || "未分类"}</p>
      <p className="text-ink-muted">备注：{t.note || "无"}</p>
    </div>
  );

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={
        snapshot
          ? `关联记账对象 · ${KIND_TITLES[snapshot.kind]}`
          : "关联记账对象"
      }
      description={
        snapshot
          ? `只读查看 · 版本 ${snapshot.version} · ${snapshot.id}`
          : offline
            ? "离线只读查看"
            : "只读查看"
      }
      titleId={titleId}
      className="w-[min(560px,calc(100vw-24px))]"
      footer={
        <Button variant="secondary" size="sm" onClick={onClose}>
          关闭
        </Button>
      }
    >
      <div className="space-y-4">
        <p className="rounded-lg border border-accent/25 bg-accent-soft/60 px-3 py-2 text-xs text-[#cfd6ff]">
          打开关联没有产生交易。修改或动账请在记账页面明确操作。
        </p>

        {loading ? (
          <p className="py-6 text-center text-xs text-ink-muted">
            正在读取关联对象…
          </p>
        ) : error ? (
          <p role="alert" className="py-4 text-xs text-danger">
            {error}
          </p>
        ) : snapshot?.data ? (
          <>
            {snapshot.kind === "account" && snapshot.data.type === "account" ? (
              <div className="space-y-2.5">
                <p className="text-sm font-semibold text-ink">
                  {snapshot.data.name}
                </p>
                {snapshot.data.currencies.map((cur) => {
                  const bal = balances?.[cur.id];
                  return (
                    <div
                      key={cur.id}
                      className="rounded-lg border border-line-subtle bg-input/50 p-3 text-xs tabular-nums"
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <Badge variant="accent">{cur.currency}</Badge>
                        <span className="text-ink-muted">
                          开账金额 {formatExactAmount(cur.initial)} · 起始{" "}
                          {cur.start_date}
                        </span>
                      </div>
                      {bal ? (
                        <p className="mt-1.5 text-sm font-semibold text-ink">
                          当前余额：{formatExactAmount(bal.exact)} {cur.currency}
                        </p>
                      ) : offline ? (
                        <p className="mt-1 text-ink-muted">
                          离线快照不含实时派生余额。
                        </p>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            ) : snapshot.kind === "transaction" &&
              snapshot.data.type === "transaction" ? (
              renderTransaction(snapshot.data)
            ) : snapshot.kind === "budget" && snapshot.data.type === "budget" ? (
              <div className="rounded-lg border border-line-subtle bg-input/50 p-3.5 text-xs tabular-nums">
                <p className="font-semibold text-ink">
                  月预算 · {snapshot.data.month}
                </p>
                <p className="mt-1 text-ink-secondary">
                  预算上限：{snapshot.data.currency}{" "}
                  {formatExactAmount(snapshot.data.limit)}
                </p>
              </div>
            ) : snapshot.kind === "bill_plan" &&
              snapshot.data.type === "bill_plan" ? (
              <div className="space-y-3 text-xs">
                <div className="flex flex-wrap items-center gap-2 text-ink-secondary">
                  <Badge variant="accent">周期计划</Badge>
                  <span className="tabular-nums">
                    起始月份 {snapshot.data.start_month}
                  </span>
                  <span>
                    · 结束日期 {snapshot.data.ended_on || "未结束"}
                  </span>
                </div>
                <div className="space-y-2">
                  {snapshot.data.revisions.map((rev) => (
                    <div
                      key={rev.from_month}
                      className="rounded-lg border border-line-subtle bg-input/50 p-3"
                    >
                      <div className="mb-1.5 flex items-center justify-between gap-2">
                        <Badge variant="outline">
                          从 {rev.from_month} 起
                        </Badge>
                        {rev.end_date ? (
                          <span className="text-ink-muted tabular-nums">
                            此版本到期：{rev.end_date}
                          </span>
                        ) : null}
                      </div>
                      {renderTerms(rev.terms)}
                    </div>
                  ))}
                </div>
              </div>
            ) : snapshot.kind === "bill_period" &&
              snapshot.data.type === "bill_period" ? (
              <div className="space-y-3 text-xs">
                <p className="font-semibold text-ink tabular-nums">
                  账期 {snapshot.data.month} · 原到期日 {snapshot.data.due_date}
                </p>
                <div className="rounded-lg border border-line-subtle bg-input/50 p-3">
                  {renderTerms(snapshot.data.terms)}
                </div>
                {snapshot.data.handling.status === "skipped" ? (
                  <Badge variant="outline">已明确跳过</Badge>
                ) : (
                  <div className="space-y-2">
                    <p className="font-mono text-[11px] break-all text-ink-secondary">
                      已确认实际交易 · {snapshot.data.handling.transaction_id}
                    </p>
                    {renderTransaction(snapshot.data.handling.actual)}
                  </div>
                )}
              </div>
            ) : null}
          </>
        ) : null}
      </div>
    </Dialog>
  );
}
