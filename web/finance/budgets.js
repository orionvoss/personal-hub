import { $, node } from "/assets/shared/dom.js";
import { on } from "./ui.js";
import { field, moneyField, option, button } from "./forms.js";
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
    $("month-cache").textContent = io.cacheLabel(r.month + " 汇总与预算");
    $("month-list").replaceChildren();
    const usedCurrencies = new Set(r.categories.map((entry) => entry.currency));
    for (const c of r.currencies) {
      if (!c.budget && !usedCurrencies.has(c.currency)) continue;
      const card = node("div");
      card.className = "card";
      const values = node("dl", undefined, "summary-values");
      for (const [label, amount] of [["收入", c.income], ["支出", c.expense], ["结余", c.net]]) {
        const item = node("div");
        item.append(node("dt", label), node("dd", formatAmount(amount.exact)));
        values.append(item);
      }
      const heading = node("div", undefined, "budget-heading");
      heading.append(node("strong", c.currency),
        button(c.budget ? "编辑预算" : "设置预算", () => openBudget(c, r.month)));
      card.append(heading, values);
      if (c.budget) {
        // Approximation is limited to the bar. Display the server's exact amounts.
        const bar = node("progress", undefined, "budget-progress");
        bar.setAttribute("aria-label", c.currency + " 预算使用进度");
        bar.max = Number(c.budget.data.limit);
        bar.value = Number(c.budget_used.exact);
        const over = c.remaining.exact.startsWith("-");
        bar.classList.toggle("over", over);
        card.append(bar, node("p", "已用 " + formatAmount(c.budget_used.exact) +
          " / " + formatAmount(c.budget.data.limit)),
          node("strong", (over ? "超出 " : "剩余 ") + formatAmount(c.remaining.exact.replace(/^-/, ""))));
      }
      $("month-list").append(card);
    }
    if (!$("month-list").childElementCount)
      $("month-list").append(node("p", "本月还没有收支或预算。", "muted"));
    $("category-totals").replaceChildren();
    if (r.categories.length) $("category-totals").append(node("h3", "本月分类汇总"));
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
  function openBudget(c, month, available = summary?.month === month ? summary.currencies : []) {
    const title = c.budget ? "编辑预算 · " + month + " / " + c.currency : "新建预算 · " + month;
    if (!editor.begin("budget", c.budget, title)) return;
    editor.current.month = month;
    editor.current.currency = c.currency;
    if (!c.budget) {
      const select = field($("fields"), "budget-currency", "币种", "", "select");
      const choices = new Set(available.filter((item) => !item.budget).map((item) => item.currency));
      choices.add(c.currency);
      for (const code of choices) option(select, code, code);
      select.value = c.currency;
      select.addEventListener("change", () => { editor.current.currency = select.value; });
    }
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
    const { month, currency } = editor.current;
    const data = await io.api("/finance/month?month=" + month);
    return openBudget(data.currencies.find((c) => c.currency === currency), month, data.currencies);
  }
  function reset() {
    summary = null;
    $("month-cache").textContent = "";
    for (const id of ["month-list", "category-totals"]) $(id).replaceChildren();
  }
  function lock() {
    $("new-budget").disabled = $("new-transaction").disabled || summary?.month !== $("month-value").value ||
      !summary?.currencies.some((item) => !item.budget);
    document
      .querySelectorAll("#month-form input,#month-form button")
      .forEach((n) => (n.disabled = !io.session || io.busy || !!io.pending));
  }
  function mount() {
    on("month-value", "input", lock);
    on("new-budget", "click", () => {
      const available = summary?.currencies.find((item) => !item.budget);
      if (available) openBudget(available, summary.month);
    });
    on("month-form", "submit", async (e) => {
      e.preventDefault();
      await io.readView(loadMonth);
    });
  }
  return { load: loadMonth, operation, reload, lock, reset, mount,
    restore: (r) => openBudget({budget: r.snapshot, currency: r.form.context.currency}, r.form.context.month) };
}
