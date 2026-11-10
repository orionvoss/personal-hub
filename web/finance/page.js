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
import { mountDeepLink } from "/assets/shared/references.js";
import { validateFinance } from "./snapshot.js";
import { formatAmount, labels } from "./presentation.js";
export function startFinancePage() {
  let editor, accounts, transactions, budgets, plans, periods;
  let features = [];
  const targetPanel=node("section");targetPanel.hidden=true;targetPanel.setAttribute("aria-label","关联记账对象");document.querySelector("main").prepend(targetPanel);
  const io = createFinanceSession({
    reset: () => {features.forEach((f) => f.reset());targetPanel.replaceChildren();targetPanel.hidden=true;},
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
    const feature = {account: accounts, transaction: transactions, adjust: transactions, budget: budgets, bill: plans, "bill-period": periods}[mode];
    if (!feature) throw new Error("不支持的记账草稿类型。");
    return feature;
  }
  features = [editor, accounts, transactions, budgets, plans, periods];
  createDraftManager({io, area: "finance", show: status});
  io.drafts.register("finance-editor", {capture: editor.capture, restore: editor.restore, label: (record) => {
    const f = record.form, v = f.values;
    return (f.title || "记账表单") + " · " + (v.name || v["bill-name"] || v["date"] || f.context.month || "") +
      (v["from-amount"] || v["to-amount"] || v["bill-amount"] || v["budget-limit"] ? " · " + (v["from-amount"] || v["to-amount"] || v["bill-amount"] || v["budget-limit"]) : "");
  }});
  async function refresh() {
    if (!io.session || io.pending || io.busy) return;
    const own = io.session;
    io.busy = true;
    io.lock();
    try {
      try { await io.sync?.(); } catch (error) {
        if (own !== io.session || !io.session.offline || error.code !== "network") throw error;
      }
      const missing = [];
      async function read(label, action, clear) {
        try { await action(); } catch (e) {
          if (own !== io.session) throw e;
          if (!io.session.offline) throw e;
          clear?.(); missing.push(label + "：" + e.message);
        }
      }
      await read("账户", () => accounts.load(), accounts.reset);
      if (!$("month-value").value && io.reference) $("month-value").value = io.reference.today.slice(0, 7);
      await read("分类", async () => transactions.setCategories((await io.api("/finance/categories")).categories));
      await read("交易筛选", () => transactions.first(), transactions.reset);
      await read("月汇总", () => budgets.load(), budgets.reset);
      await read("周期计划", () => plans.load(false), plans.reset);
      await read("账期", () => periods.load(false), periods.reset);
      status((io.session.offline ? "正在查看本机缓存。" : "数据已更新。") +
        (io.reference ? "记账参考日期 " + io.reference.today + " · " + io.reference.time_zone : "") +
        (missing.length ? " 未缓存范围不可用：" + missing.join("；") : ""), !!missing.length);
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
  mountDeepLink(io,{allowed:["entry"],show:(error)=>status(error.message,true),open:async(_kind,id)=>{
    const own=io.session,result=own.offline?{finance:own.state.get("finance:"+id)}:await io.api("/finance/entries/"+id),snapshot=result.finance;if(own!==io.session)return;
    if(!snapshot||snapshot.deleted||snapshot.id!==id)throw new Error("这项记账对象已删除，或未在本机缓存。");validateFinance(snapshot);const data=snapshot.data,lines=[];
    const amount=(value)=>formatAmount(typeof value==="string"?value:value.exact),leg=(label,value)=>{if(value)lines.push(label+"："+accounts.text(value.endpoint)+" · "+amount(value.amount));};
    const transaction=(value)=>{lines.push((labels[value.kind]||value.kind)+" · "+value.date+" "+value.minute);leg("付款",value.from);leg("收款",value.to);lines.push("分类："+(value.category||"未分类"),"计入预算："+(value.included_in_budget?"是":"否"),"备注："+(value.note||"无"));};
    const terms=(value)=>{lines.push(value.name+" · "+(labels[value.kind]||value.kind),"计划金额："+value.currency+" "+amount(value.amount),"计划日期：每月 "+value.day+" 日","账户："+accounts.text(value.endpoint),"分类："+(value.category||"未分类"),"备注："+(value.note||"无"));};
    if(snapshot.kind==="account"){lines.push(data.name);for(const currency of data.currencies){lines.push(currency.currency+" · 开账金额 "+amount(currency.initial)+" · 起始日期 "+currency.start_date);if(result.balances?.[currency.id])lines.push("当前余额："+amount(result.balances[currency.id]));}}
    else if(snapshot.kind==="transaction")transaction(data);
    else if(snapshot.kind==="budget")lines.push("月预算 · "+data.month,"预算上限："+data.currency+" "+amount(data.limit));
    else if(snapshot.kind==="bill_plan"){lines.push("周期计划 · 起始月份 "+data.start_month,"结束日期："+(data.ended_on||"未结束"));for(const revision of data.revisions){lines.push("\n从 "+revision.from_month+" 起的计划");terms(revision.terms);if(revision.end_date)lines.push("此版本到期："+revision.end_date);}}
    else if(snapshot.kind==="bill_period"){lines.push("账期 "+data.month+" · 原到期日 "+data.due_date);terms(data.terms);lines.push(data.handling.status==="skipped"?"已明确跳过":"已确认实际交易 · "+data.handling.transaction_id);if(data.handling.actual){lines.push("\n实际交易");transaction(data.handling.actual);}}
    const body=node("div");for(const line of lines)body.append(node("p",line));targetPanel.replaceChildren(node("h2","关联记账对象"),node("p","只读查看 · 版本 "+snapshot.version+" · "+snapshot.id),body,node("p","打开关联没有产生交易。修改或动账请在记账页面明确操作。"));targetPanel.hidden=false;targetPanel.scrollIntoView({block:"start"});
  }});
  io.lock();
}
