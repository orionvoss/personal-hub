import { bindDateNavigation } from "/assets/shared/date-picker.js";
import { $, node } from "/assets/shared/dom.js";
import { on, readMessage } from "./ui.js";
import { field, moneyField, option, button } from "./forms.js";
import { formatAmount, labels } from "./presentation.js";
export function createBudgets({ io, editor }) {
  let summary = null, request = 0, loading = "";
  function choices(data) {
    const used = new Set(data.categories.map((entry) => entry.currency));
    return data.currencies.filter((item) => !item.budget)
      .sort((a, b) => Number(used.has(b.currency)) - Number(used.has(a.currency)));
  }
  async function loadMonth(manual = false) {
    const value = $("month-value").value;
    if (manual && value && (loading === value || summary?.month === value)) return;
    reset();
    lock();
    const month = $("month-value").value, ticket = request, own = io.session;
    if (!month || !$("month-value").validity.valid) {
      $("month-cache").textContent = "请选择有效月份，或点击回到本月。";
      return;
    }
    const current = () => own === io.session && ticket === request && month === $("month-value").value;
    $("month-cache").textContent = "正在读取 " + month + "…";
    loading = month;
    let r;
    try {
      r = await io.api("/finance/month?month=" + month);
      if (!current()) return;
      if (r.month !== month) throw new Error("返回的月份不一致，请刷新。");
    } catch (error) {
      if (!current()) return;
      loading = "";
      $("month-cache").textContent = "所选月份不可用：" + readMessage(error);
      if (!manual) throw error;
      return;
    }
    loading = "";
    summary = r;
    io.reference = r.reference || io.reference;
    $("month-cache").textContent = io.cacheLabel(r.month + " 汇总与预算");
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
        button(c.budget ? "编辑预算" : "设置预算", () => {
          if (current()) openBudget(c, month);
        }));
      card.append(heading, values);
      if (c.budget) {
        const bar = node("progress", undefined, "budget-progress");
        bar.setAttribute("aria-label", c.currency + " 预算使用进度");
        const used = Number(c.budget_used.exact), limit = Number(c.budget.data.limit);
        bar.max = limit;
        bar.value = used;
        const over = c.remaining.exact.startsWith("-");
        const near = !over && used >= limit * 0.8;
        const state = over ? "已超支" : near ? (Number(c.remaining.exact) === 0 ? "已用完" : "接近用完") : "正常";
        const percent = (used / limit * 100).toFixed(1);
        const ratio = percent === "100.0" && over ? ">100" :
          percent === "100.0" && Number(c.remaining.exact) > 0 ? "<100" : percent;
        bar.classList.toggle("over", over);
        bar.classList.toggle("near", near);
        card.append(bar, node("p", state + " · " + ratio + "% · 已用 " + formatAmount(c.budget_used.exact) +
          " / " + formatAmount(c.budget.data.limit)),
          node("strong", (over ? "超出 " : "剩余 ") + formatAmount(c.remaining.exact.replace(/^-/, ""))));
      } else card.append(node("p", "未设置预算", "muted"));
      const totals = node("details", undefined, "query-details");
      totals.append(node("summary", "分类汇总"));
      for (const item of r.categories) {
        if (item.currency !== c.currency) continue;
        totals.append(node("p", labels[item.kind] + " / " + (item.category || "未分类") +
          " " + formatAmount(item.amount.exact)));
      }
      if (totals.childElementCount > 1) card.append(totals);
      $("month-list").append(card);
    }
    if (!$("month-list").childElementCount)
      $("month-list").append(node("p", "本月还没有收支或预算。", "muted"));
    io.lock();
  }
  function openBudget(c, month, available) {
    const selectable = !c.budget && !!available;
    const title = (c.budget ? "编辑预算" : "新建预算") + " · " + month + (selectable ? "" : " / " + c.currency);
    if (!editor.begin("budget", c.budget, title)) return;
    editor.current.month = month;
    editor.current.currency = c.currency;
    if (selectable) {
      const select = field($("fields"), "budget-currency", "币种", "", "select");
      for (const { currency } of available) option(select, currency, currency);
      select.value = c.currency;
      select.addEventListener("change", () => { editor.current.currency = select.value; });
    }
    moneyField($("fields"), "budget-limit", "正数上限", c.budget?.data.limit || "");
    io.lock();
    editor.ready();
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
  async function reload(check) {
    const { month, currency } = editor.current;
    const data = await io.api("/finance/month?month=" + month);
    check();
    const selected = data.currencies.find((c) => c.currency === currency);
    if (data.month !== month || !selected || (editor.current.snapshot && !selected.budget))
      throw new Error("原预算不可用，请刷新月份后核对。");
    return openBudget(selected, month, $("budget-currency") ? choices(data) : null);
  }
  function reset() {
    request++;
    summary = null;
    $("month-cache").textContent = "";
    loading = "";
    $("month-list").replaceChildren();
    if (!io.session) $("month-value").value = "";
  }
  function lock() {
    $("new-budget").disabled = $("new-transaction").disabled || summary?.month !== $("month-value").value ||
      !summary?.currencies.some((item) => !item.budget);
    const disabled = !io.session || io.busy || io.accessing || !!io.pending || !!io.completion;
    for (const id of ["month-value", "month-prev", "month-next", "month-current"]) $(id).disabled = disabled;
    $("month-current").disabled ||= !io.reference;
  }
  function mount() {
    bindDateNavigation($("month-value"), on, () => loadMonth(true), () => {
      reset();
      lock();
      $("month-cache").textContent = "按 Enter 或离开月份框后查看汇总。";
    });
    for (const [id, delta] of [["month-prev", -1], ["month-next", 1], ["month-current", 0]])
      on(id, "click", () => {
        const input = $("month-value");
        if (!delta || !input.value) {
          if (!io.reference) throw new Error("请先联网读取记账参考日期。");
          input.value = io.reference.today.slice(0, 7);
        }
        if (delta) input.stepUp(delta);
        return loadMonth(true);
      });
    on("new-budget", "click", () => {
      if (summary?.month !== $("month-value").value) return;
      const available = choices(summary);
      if (available.length) openBudget(available[0], summary.month, available);
    });
  }
  return { load: loadMonth, operation, reload, lock, reset, mount,
    restore: (r) => openBudget({budget: r.snapshot, currency: r.form.context.currency}, r.form.context.month) };
}
