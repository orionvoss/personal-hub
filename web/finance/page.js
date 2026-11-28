import { $, node } from "/assets/shared/dom.js";
import { status } from "./ui.js";
import { createDraftManager } from "/assets/shared/drafts.js";
import { createFinanceSession } from "./session.js";
import { createEditor } from "./editor.js";
import { createAccounts } from "./accounts.js";
import { createTransactions } from "./transactions.js";
import { createBudgets } from "./budgets.js";
import { createBillPlans } from "./bills/plans.js";
import { createBillPeriods } from "./bills/periods.js";
import { mountFinanceReference } from "./reference.js";
import { mountFinanceWorkspace } from "./workspace.js";
export function startFinancePage() {
  let editor, accounts, transactions, budgets, plans, periods;
  let features = [];
  const targetPanel = node("section");
  targetPanel.hidden = true;
  targetPanel.setAttribute("aria-label", "关联记账对象");
  document.querySelector("main").prepend(targetPanel);
  const io = createFinanceSession({
    reset: () => {
      features.forEach((f) => f.reset());
      targetPanel.replaceChildren();
      targetPanel.hidden = true;
    },
    lockFeatures: () => features.forEach((f) => f.lock()),
    refresh,
    getEditor: () => editor,
    rememberTransaction: (data) => transactions.remember(data),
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
    endpoint: (id) => accounts.endpoint(id),
    restoreForm: (record) => featureFor(record.form.mode).restore(record),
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
  function featureFor(mode) {
    const feature = {
      account: accounts,
      transaction: transactions,
      adjust: transactions,
      budget: budgets,
      bill: plans,
      "bill-period": periods,
    }[mode];
    if (!feature) throw new Error("不支持的记账草稿类型。");
    return feature;
  }
  features = [editor, accounts, transactions, budgets, plans, periods];
  createDraftManager({ io, area: "finance", show: status });
  io.drafts.register("finance-editor", {
    capture: editor.capture,
    restore: editor.restore,
    label: (record) => {
      const f = record.form,
        v = f.values;
      return (
        (f.title || "记账表单") +
        " · " +
        (v.name || v["bill-name"] || v["date"] || f.context.month || "") +
        (v["from-amount"] || v["to-amount"] || v["bill-amount"] || v["budget-limit"]
          ? " · " + (v["from-amount"] || v["to-amount"] || v["bill-amount"] || v["budget-limit"])
          : "")
      );
    },
  });
  async function refresh({ sync = true } = {}) {
    if (!io.session || io.pending || io.busy) return;
    const own = io.session;
    io.busy = true;
    io.lock();
    try {
      try {
        if (sync) await io.sync?.();
      } catch (error) {
        if (own !== io.session || !io.session.offline || error.code !== "network") throw error;
      }
      const missing = [];
      async function read(label, action, clear) {
        try {
          await action();
        } catch (e) {
          if (own !== io.session) throw e;
          if (!io.session.offline) throw e;
          clear?.();
          missing.push(label + "：" + e.message);
        }
      }
      await read("账户", () => accounts.load(), accounts.reset);
      if (!$("month-value").value && io.reference)
        $("month-value").value = io.reference.today.slice(0, 7);
      await read("分类", async () =>
        transactions.setCategories((await io.api("/finance/categories")).categories),
      );
      await read("交易筛选", () => transactions.first(), transactions.reset);
      await read("月汇总", () => budgets.load(), budgets.reset);
      await read("周期计划", () => plans.load(false), plans.reset);
      await read("账期", () => periods.load(false), periods.reset);
      status(
        (io.session.offline ? "正在查看本机缓存。" : "数据已更新。") +
          (io.reference
            ? "记账参考日期 " + io.reference.today + " · " + io.reference.time_zone
            : "") +
          (missing.length ? " 未缓存范围不可用：" + missing.join("；") : ""),
        !!missing.length,
      );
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
  mountFinanceWorkspace(io);
  mountFinanceReference({ io, accounts, targetPanel });
  io.lock();
}
