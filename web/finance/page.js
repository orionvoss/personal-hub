import { $ } from "/assets/shared/dom.js";
import { status } from "./ui.js";
import { createFinanceSession } from "./session.js";
import { createEditor } from "./editor.js";
import { createAccounts } from "./accounts.js";
import { createTransactions } from "./transactions.js";
import { createBudgets } from "./budgets.js";
import { createBillPlans } from "./bills/plans.js";
import { createBillPeriods } from "./bills/periods.js";
export function startFinancePage() {
  let editor, accounts, transactions, budgets, plans, periods;
  let features = [];
  const io = createFinanceSession({
    reset: () => features.forEach((f) => f.reset()),
    lockFeatures: () => features.forEach((f) => f.lock()),
    refresh,
    getEditor: () => editor,
  });
  editor = createEditor({
    io,
    operation: () =>
      ({
        account: accounts,
        transaction: transactions,
        adjust: transactions,
        budget: budgets,
        bill: plans,
        "bill-period": periods,
      })[editor.current.mode].operation(),
    reload,
  });
  accounts = createAccounts({
    io,
    editor,
    openAdjust: (...args) => transactions.openAdjust(...args),
  });
  transactions = createTransactions({ io, editor, accounts });
  budgets = createBudgets({ io, editor });
  plans = createBillPlans({
    io,
    editor,
    accounts,
    loadPeriods: (...args) => periods.load(...args),
  });
  periods = createBillPeriods({ io, editor, accounts, transactions });
  features = [editor, accounts, transactions, budgets, plans, periods];
  async function refresh() {
    if (!io.session || io.pending || io.busy) return;
    const own = io.session;
    io.busy = true;
    io.lock();
    try {
      await accounts.load();
      if (!$("month-value").value) $("month-value").value = io.reference.today.slice(0, 7);
      const r = await io.api("/finance/categories");
      transactions.setCategories(r.categories);
      await transactions.first();
      await budgets.load();
      await plans.load(false);
      await periods.load(false);
      status("数据已更新 · 记账参考日期 " + io.reference.today + " · " + io.reference.time_zone);
    } finally {
      if (own === io.session) {
        io.busy = false;
        io.lock();
      }
    }
  }
  async function reload(editing) {
    const s = editing.snapshot;
    if (editing.mode === "account") return accounts.open(s?.id);
    if (editing.mode === "transaction") return transactions.open(s?.id);
    if (editing.mode === "bill") {
      await accounts.load();
      return plans.open(s?.id);
    }
    if (editing.mode === "bill-period")
      return periods.open(editing.period.plan_id, editing.period.month);
    if (editing.mode === "adjust")
      return transactions.openAdjust(
        s ? (await io.api("/finance/entries/" + s.id)).finance : null,
        editing.endpoint,
      );
    if (editing.mode === "budget") return budgets.reload();
  }
  for (const feature of features) feature.mount();
  io.lock();
}
