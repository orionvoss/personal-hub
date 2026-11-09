import { $, node } from "/assets/shared/dom.js";
import { on } from "./ui.js";
import { moneyField, button } from "./forms.js";
import { formatAmount, labels } from "./presentation.js";
export function createBudgets({ io, editor }) {
  let summary = null;
  async function loadMonth() {
    const r = await io.api("/finance/month?month=" + $("month-value").value);
    summary = r;
    $("month-list").replaceChildren();
    for (const c of r.currencies) {
      const card = node("div");
      card.className = "card";
      card.append(
        node(
          "strong",
          c.currency +
            " · 收入 " +
            formatAmount(c.income.exact) +
            " · 支出 " +
            formatAmount(c.expense.exact) +
            " · 结余 " +
            formatAmount(c.net.exact),
        ),
        node(
          "p",
          "预算 " +
            (c.budget ? formatAmount(c.budget.data.limit) : "未设置") +
            " · 已用 " +
            formatAmount(c.budget_used.exact) +
            (c.remaining ? " · 剩余 " + formatAmount(c.remaining.exact) : ""),
        ),
        button(c.budget ? "编辑预算" : "设置预算", () => openBudget(c)),
      );
      $("month-list").append(card);
    }
    $("category-totals").replaceChildren(node("h3", "本月分类汇总"));
    for (const c of r.categories)
      $("category-totals").append(
        node(
          "p",
          c.currency +
            " " +
            labels[c.kind] +
            " / " +
            (c.category || "未分类") +
            " " +
            formatAmount(c.amount.exact),
        ),
      );
  }
  function openBudget(c) {
    if (!editor.begin("budget", c.budget, "月预算 · " + summary.month + " / " + c.currency)) return;
    editor.current.month = summary.month;
    editor.current.currency = c.currency;
    moneyField($("fields"), "budget-limit", "正数上限", c.budget?.data.limit || "");
    io.lock();
  }
  function operation() {
    return {
      type: "put",
      data: {
        type: "budget",
        month: editor.current.month,
        currency: editor.current.currency,
        limit: $("budget-limit").value,
      },
    };
  }
  async function reload() {
    const code = editor.current.currency;
    await loadMonth();
    return openBudget(summary.currencies.find((c) => c.currency === code));
  }
  function reset() {
    summary = null;
    for (const id of ["month-list", "category-totals"]) $(id).replaceChildren();
  }
  function lock() {
    document
      .querySelectorAll("#month-form input,#month-form button")
      .forEach((n) => (n.disabled = !io.session || io.busy || !!io.pending));
  }
  function mount() {
    on("month-form", "submit", async (e) => {
      e.preventDefault();
      await io.readView(loadMonth);
    });
  }
  return { load: loadMonth, operation, reload, lock, reset, mount };
}
