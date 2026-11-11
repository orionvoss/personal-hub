import { $, node } from "/assets/shared/dom.js";
import { on } from "./ui.js";
import { moneyField, button } from "./forms.js";
import { formatAmount, labels } from "./presentation.js";
export function createBudgets({ io, editor }) {
  let summary = null;
  async function loadMonth() {
    let r;
    try { r = await io.api("/finance/month?month=" + $("month-value").value); }
    catch (error) {
      reset();
      $("month-cache").textContent = "所选月份不可用：" + error.message;
      throw error;
    }
    summary = r;
    io.reference = r.reference || io.reference;
    $("month-cache").textContent = io.cacheLabel("本月汇总与预算");
    $("month-list").replaceChildren();
    for (const c of r.currencies) {
      const card = node("div");
      card.className = "card";
      const values = node("dl", undefined, "summary-values");
      for (const [label, amount] of [["收入", c.income], ["支出", c.expense], ["结余", c.net]]) {
        const item = node("div");
        item.append(node("dt", label), node("dd", formatAmount(amount.exact)));
        values.append(item);
      }
      card.append(
        node("strong", c.currency), values,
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
  function openBudget(c, month = summary.month) {
    if (!editor.begin("budget", c.budget, "月预算 · " + month + " / " + c.currency)) return;
    editor.current.month = month;
    editor.current.currency = c.currency;
    moneyField($("fields"), "budget-limit", "正数上限", c.budget?.data.limit || "");
    io.lock();
    io.drafts?.begin("finance-editor");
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
    $("month-cache").textContent = "";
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
  return { load: loadMonth, operation, reload, lock, reset, mount,
    restore: (r) => openBudget({budget: r.snapshot, currency: r.form.context.currency}, r.form.context.month) };
}
