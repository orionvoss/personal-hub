import { businessClock } from "./entry-defaults.js";
import { mountDatePicker } from "/assets/shared/date-picker.js";
import { $, node } from "/assets/shared/dom.js";
import { readMessage, status, show } from "./ui.js";
import { createDraftManager } from "/assets/shared/drafts.js";
import { createFinanceSession } from "./session.js";
import { historyDirectory } from "./snapshot.js";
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
  const loadedViews = new Set();
  let accountsReady = false, categoriesReady = false, panelRequested = false;
  const targetPanel = node("section");
  targetPanel.hidden = true;
  targetPanel.setAttribute("aria-label", "关联记账对象");
  document.querySelector("main").prepend(targetPanel);
  const io = createFinanceSession({
    reset: () => {
      features.forEach((f) => f.reset());
      invalidateViews();
      targetPanel.replaceChildren();
      targetPanel.hidden = true;
    },
    lockFeatures: () => {
      features.forEach((f) => f.lock());
      if (panelRequested && !io.busy && !io.accessing) queueMicrotask(loadRequestedPanel);
    },
    refresh,
    getEditor: () => editor,
    onReceipt(result, item) {
      const snapshot = result.finance;
      if (item.body.operation?.type === "put" && snapshot?.kind === "transaction" && !snapshot.deleted)
        transactions.remember(snapshot.data);
    },
    changesApplied(changes) {
      for (const change of changes) {
        if (change.entity_type !== "finance") continue;
        switch (change.finance.kind) {
          case "transaction":
            // Confirmed bill periods can also display a changed or deleted transaction.
            invalidateViews();
            return;
          case "account":
            accountsReady = false;
            for (const panel of ["accounts", "history", "bills"]) loadedViews.delete(panel);
            break;
          case "budget":
            loadedViews.delete("month");
            break;
          case "bill_plan":
          case "bill_period":
            loadedViews.delete("bills");
            break;
        }
      }
    },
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
    showProcessed: (plan) => periods.showProcessed(plan),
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
  mountDatePicker((field) => {
    if (io.session?.offline) return businessClock().date;
    if (field.id === "date" && field.max) return field.max;
    return io.reference?.today || businessClock().date;
  });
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
  function invalidateViews() {
    loadedViews.clear();
    accountsReady = categoriesReady = false;
  }
  async function loadAccountsForReference() {
    if (accounts.sequence !== io.session.cursor || io.session.syncIncomplete) await accounts.load(undefined, true);
  }
  const activePanel = () => document.querySelector('.finance-panel[data-workspace-panel]:not([hidden])')?.id || "history";

  async function loadViews(own, strict) {
    const missing = [];
    async function read(label, action, clear) {
      try {
        await action();
        if (strict && own.offline) throw new Error("网络连接中断，当前只有本机缓存。");
        return true;
      } catch (error) {
        if (own !== io.session) throw error;
        if (strict || !own.offline) throw new Error(label + "：" + readMessage(error), { cause: error });
        clear?.();
        missing.push(label + "：" + readMessage(error));
        return false;
      }
    }
    while (io.session === own) {
      const panel = activePanel();
      if (loadedViews.has(panel)) break;
      const needsAccounts = panel === "accounts";
      const readAccounts = () => !accountsReady ? read("账户", () => accounts.load(), accounts.reset)
        .then((loaded) => { accountsReady = loaded; return loaded; }) : null;
      const readCategories = () => !categoriesReady
        ? read("分类", async () => transactions.setCategories((await io.api("/finance/categories")).categories))
          .then((loaded) => { categoriesReady = loaded; return loaded; }) : null;
      const directoryNeeded = panel === "bills" || (panel === "month" && !io.reference);
      const dependencies = Promise.all([needsAccounts && readAccounts(), panel === "bills" && readCategories(),
        directoryNeeded && !accountsReady && (accounts.sequence !== own.cursor || !io.reference) &&
          read("账户目录", () => accounts.load(undefined, true), accounts.reset)]);
      const views = [dependencies];
      if (panel === "history") {
        views.push(read("流水", () => transactions.first((sequence) => {
          const directory = historyDirectory(own, sequence);
          if (!directory) {
            accountsReady = categoriesReady = false;
            return Promise.all([read("账户目录", () => accounts.load(undefined, true), accounts.reset), readCategories()]);
          }
          accounts.setDirectory(directory.accounts, sequence);
          transactions.setCategories(directory.categories);
          categoriesReady = true;
        }), transactions.unavailable));
      }
      if (panel === "month") views.push(read("月汇总", async () => {
        await dependencies;
        if (!$("month-value").value && io.reference) $("month-value").value = io.reference.today.slice(0, 7);
        await budgets.load();
      }, budgets.reset));
      if (panel === "bills") {
        views.push(read("周期计划", () => plans.load(false), plans.reset));
        views.push(read("账期", async () => { await dependencies; await periods.load(false); }, periods.reset));
      }
      const results = await Promise.allSettled(views);
      const failure = results.find((result) => result.status === "rejected");
      if (failure) throw failure.reason;
      if (io.session !== own) return;
      if (!missing.length) loadedViews.add(panel);
      if (activePanel() === panel) break;
    }
    if (io.session !== own) return;
    status((own.offline ? "正在查看本机缓存。" : "数据已更新。") +
      (io.reference ? "记账参考日期 " + io.reference.today + " · " + io.reference.time_zone : "") +
      (missing.length ? " 未缓存范围不可用：" + missing.join("；") : ""), !!missing.length);
  }

  async function refresh({ sync = true, invalidate = sync, confirmedWrite = false } = {}) {
    if (!io.session || io.pending || (io.busy && !confirmedWrite)) return;
    const own = io.session;
    if (confirmedWrite) return loadViews(own, true);
    io.busy = true;
    io.lock();
    try {
      try {
        if (invalidate) invalidateViews();
        if (sync) await io.sync?.();
      } catch (error) {
        if (own !== io.session || !io.session.offline || error.code !== "network") throw error;
      }
      await loadViews(own, false);
    } finally {
      if (own === io.session) {
        io.busy = false;
        io.lock();
      }
    }
  }
  function loadRequestedPanel() {
    if (!panelRequested || !io.session || io.busy || io.accessing || io.pending || io.completion) return;
    panelRequested = false;
    if (!loadedViews.has(activePanel())) void refresh({ sync: false }).catch(show);
  }
  document.addEventListener("personal-hub-panel-change", () => {
    panelRequested = true;
    loadRequestedPanel();
  });
  async function reload(editing, check) {
    const s = editing.snapshot;
    if (editing.mode === "account") return accounts.open(s.id, undefined, check);
    if (editing.mode === "transaction") return transactions.open(s.id, undefined, { check });
    if (editing.mode === "bill") {
      await accounts.load(check, true);
      return plans.open(s.id, undefined, check);
    }
    if (editing.mode === "bill-period")
      return periods.open(editing.period.plan_id, editing.period.month, undefined, check);
    if (editing.mode === "adjust") {
      const latest = s ? (await io.api("/finance/entries/" + s.id)).finance : null;
      check();
      if (latest?.deleted) throw new Error("原余额调整已删除。");
      return transactions.openAdjust(latest, editing.endpoint, undefined, undefined, check);
    }
    if (editing.mode === "budget") return budgets.reload(check);
  }
  window.addEventListener("personal-hub-display-zone", () => {
    invalidateViews();
    if (!io.session || io.session.offline) return;
    const month = $("month-value");
    if (io.reference && month.value === io.reference.today.slice(0, 7)) month.value = "";
    io.reference = null;
    panelRequested = true;
    if (!io.busy && !io.accessing) loadRequestedPanel();
  });
  for (const feature of features) feature.mount();
  mountFinanceWorkspace(io);
  mountFinanceReference({ io, accounts, targetPanel, loadAccountsForReference });
  io.lock();
}
