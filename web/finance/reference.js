import { node } from "/assets/shared/dom.js";
import { status } from "./ui.js";
import { mountDeepLink } from "/assets/shared/references.js";
import { validateFinance } from "./snapshot.js";
import { formatAmount, labels } from "./presentation.js";

const amount = (value) => formatAmount(typeof value === "string" ? value : value.exact);
export function transactionLines(accounts, value) {
  const lines = [labels[value.kind] + " · " + value.date + " " + value.minute];
  for (const [label, leg] of [["付款", value.from], ["收款", value.to]])
    if (leg) lines.push(label + "：" + accounts.text(leg.endpoint) + " · " + amount(leg.amount));
  lines.push("分类：" + (value.category || "未分类"));
  if (value.kind === "expense") lines.push("计入预算：" + (value.included_in_budget ? "是" : "否"));
  lines.push("备注：" + (value.note || "无"));
  return lines;
}

// Read-only navigation into a finance object never opens a write operation.
export function mountFinanceReference({ io, accounts, targetPanel, loadAccountsForReference }) {
  mountDeepLink(io, {
    allowed: ["entry"],
    show: (error) => status(error.message, true),
    open: async (_kind, id) => {
      const own = io.session,
        result = own.offline
          ? { finance: own.state.get("finance:" + id) }
          : await io.api("/finance/entries/" + id),
        snapshot = result.finance;
      if (own !== io.session) return;
      if (!snapshot || snapshot.deleted || snapshot.id !== id)
        throw new Error("这项记账对象已删除，或未在本机缓存。");
      validateFinance(snapshot);
      if (["transaction", "bill_plan", "bill_period"].includes(snapshot.kind)) {
        try { await loadAccountsForReference(); }
        catch (error) { if (!own.offline) throw error; }
        if (own !== io.session) return;
      }
      const data = snapshot.data,
        lines = [];
      const transaction = (value) => lines.push(...transactionLines(accounts, value));
      const terms = (value) => {
        lines.push(
          value.name + " · " + (labels[value.kind] || value.kind),
          "计划金额：" + value.currency + " " + amount(value.amount),
          "计划日期：每月 " + value.day + " 日",
          "账户：" + accounts.text(value.endpoint),
          "分类：" + (value.category || "未分类"),
          "备注：" + (value.note || "无"),
        );
      };
      if (snapshot.kind === "account") {
        lines.push(data.name);
        for (const currency of data.currencies) {
          lines.push(
            currency.currency +
              " · 开账金额 " +
              amount(currency.initial) +
              " · 起始日期 " +
              currency.start_date,
          );
          if (result.balances?.[currency.id])
            lines.push("当前余额：" + amount(result.balances[currency.id]));
        }
      } else if (snapshot.kind === "transaction") transaction(data);
      else if (snapshot.kind === "budget")
        lines.push(
          "月预算 · " + data.month,
          "预算上限：" + data.currency + " " + amount(data.limit),
        );
      else if (snapshot.kind === "bill_plan") {
        lines.push(
          "周期计划 · 起始月份 " + data.start_month,
          "结束日期：" + (data.ended_on || "未结束"),
        );
        for (const revision of data.revisions) {
          lines.push("\n从 " + revision.from_month + " 起的计划");
          terms(revision.terms);
          if (revision.end_date) lines.push("此版本到期：" + revision.end_date);
        }
      } else if (snapshot.kind === "bill_period") {
        lines.push("账期 " + data.month + " · 原到期日 " + data.due_date);
        terms(data.terms);
        lines.push(
          data.handling.status === "skipped"
            ? "已明确跳过"
            : "已确认实际交易 · " + data.handling.transaction_id,
        );
        if (data.handling.actual) {
          lines.push("\n实际交易");
          transaction(data.handling.actual);
        }
      }
      const body = node("div");
      for (const line of lines) body.append(node("p", line));
      targetPanel.replaceChildren(
        node("h2", "关联记账对象"),
        node("p", "只读查看 · 版本 " + snapshot.version + " · " + snapshot.id),
        body,
        node("p", "打开关联没有产生交易。修改或动账请在记账页面明确操作。"),
      );
      targetPanel.hidden = false;
      targetPanel.scrollIntoView({ block: "start" });
    },
  });
}
