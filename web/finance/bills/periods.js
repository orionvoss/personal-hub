import { $, node } from "/assets/shared/dom.js";
import { on } from "../ui.js";
import { button } from "../forms.js";
import { labels } from "../presentation.js";
export function createBillPeriods({ io, editor, accounts, transactions }) {
  let billPeriods = null,
    billCursor = null,
    billStamp = null,
    billToday = null,
    billFilter = null;
  const billLabels = {
    future: "未来计划",
    due: "今天到期",
    overdue: "逾期待处理",
    skipped: "已跳过",
    confirmed: "已确认",
    transaction_deleted: "已确认／交易已删除",
  };
  async function loadBillPeriods(next = false) {
    if (!next) {
      billCursor = null;
      billStamp = null;
      billToday = null;
      billFilter = { status: $("bill-status").value };
      for (const [key, id] of [
        ["plan_id", "bill-plan-id"],
        ["start_date", "bill-start"],
        ["end_date", "bill-end"],
      ])
        if ($(id).value) billFilter[key] = $(id).value;
    } else billCursor = billPeriods.next;
    const q = new URLSearchParams({ ...billFilter, limit: "25" });
    if (next) {
      q.set("after_date", billCursor.after_date);
      q.set("after_id", billCursor.after_id);
      q.set("at_sequence", billStamp);
      q.set("at_today", billToday);
    }
    try {
      const r = await io.api("/finance/bill-periods?" + q);
      billPeriods = r;
      io.reference = r.reference;
      billStamp = r.reference_sequence;
      billToday = r.reference.today;
      $("bill-periods").replaceChildren();
      for (const p of r.periods) {
        const card = node("div");
        card.className = "card";
        card.append(
          node("strong", p.terms.name + " · " + p.month + " · " + billLabels[p.status]),
          node("p", "到期 " + p.due_date + " · 计划 " + p.terms.amount + " " + p.terms.currency),
        );
        if (p.transaction && !p.transaction.deleted) {
          card.append(
            node(
              "p",
              "当前实际 " + labels[p.transaction.data.kind] + " · " + p.transaction.data.date,
            ),
          );
          for (const [side, leg] of [
            ["付款", p.transaction.data.from],
            ["收款", p.transaction.data.to],
          ])
            if (leg)
              card.append(node("p", side + " " + leg.amount + " · " + accounts.text(leg.endpoint)));
        }
        card.append(button("单期详情 / 手动确认", () => openBillPeriod(p.plan_id, p.month)));
        $("bill-periods").append(card);
      }
      $("bill-page-info").textContent =
        "本页 " +
        r.periods.length +
        " 期" +
        (r.has_more ? "，还有下一页；这不是全部结果。" : "，已到末页。") +
        " · 记账参考日期 " +
        r.reference.today +
        " · 范围 " +
        r.bounds.start_date +
        " 至 " +
        r.bounds.end_date;
    } catch (e) {
      billPeriods = null;
      $("bill-periods").replaceChildren();
      $("bill-page-info").textContent = "账期查询失败，请读取第一页；未显示旧结果。";
      throw e;
    }
  }
  async function openBillPeriod(id, month, restored) {
    if (!restored) await accounts.load();
    const r = restored ? {period: restored.form.context.period, reference: restored.form.reference} : await io.api("/finance/bills/" + id + "/periods/" + month),
      p = r.period;
    if (
      !editor.begin(
        "bill-period",
        p.finance,
        p.terms.name + " · " + month + " · " + billLabels[p.status],
      )
    )
      return;
    editor.current.period = p;
    editor.current.entityId = p.id;
    editor.current.endpointContext = structuredClone(restored?.form.context.endpointContext || {});
    io.reference = r.reference;
    const f = $("fields");
    f.append(
      node(
        "p",
        "原到期日 " +
          p.due_date +
          " · 计划金额 " +
          p.terms.amount +
          " " +
          p.terms.currency +
          " · " +
          accounts.text(p.terms.endpoint),
      ),
    );
    if (["due", "overdue"].includes(p.status)) {
      f.append(
        node(
          "p",
          "以下为真实入账表单。确认将同时保存交易和账期，重复点击或网络重试不会生成第二笔。",
        ),
      );
      if (!p.default_endpoint_valid)
        f.append(
          node(
            "p",
            "原默认账户币种已失效或尚未开账。请明确选择同币种的有效账户；系统不会自动替换。",
          ),
        );
      const leg = { endpoint: p.terms.endpoint, amount: p.terms.amount };
      transactions.fields({
        kind: p.terms.kind,
        date: r.reference.today,
        minute: "12:00",
        from: p.terms.kind === "expense" ? leg : null,
        to: p.terms.kind === "income" ? leg : null,
        category: p.terms.category,
        note: p.terms.note,
        included_in_budget: p.terms.included_in_budget,
      });
      $("kind").dataset.immutable = "true";
      for (const id of ["from-endpoint", "to-endpoint"]) {
        const select = $(id),
          value = select.value;
        for (const o of [...select.options])
          if (o.value && (editor.current.endpointContext[o.value] || accounts.endpoint(o.value))?.currency !== p.terms.currency) o.remove();
        select.value = value;
      }
      $("save").textContent = "手动确认并入账";
      const skip = button("跳过这一期", async () => {
        if (!editor.current.skipArmed) {
          editor.current.skipArmed = true;
          skip.textContent = "确认跳过（不能撤销）";
          return;
        }
        await io.submit({
          type: "skip_bill",
          plan_id: p.plan_id,
          plan_version: p.plan_version,
          month: p.month,
        });
      });
      skip.dataset.onlineAction = "";
      f.append(skip);
    } else if (p.status === "future") {
      f.append(node("p", "未来计划可查看，到期后才能手动确认或跳过。"));
    } else {
      f.append(node("p", "已处理事实永久保留，这一期不会重新开放。"));
      const h = p.finance.data.handling;
      if (h.status === "confirmed") {
        const a = h.actual,
          leg = a.from || a.to;
        f.append(
          node(
            "p",
            "首次确认实际金额 " +
              leg.amount +
              " " +
              p.terms.currency +
              " · 日期 " +
              a.date +
              " " +
              a.minute +
              " · 交易 ID " +
              h.transaction_id,
          ),
        );
        if (p.transaction.deleted)
          f.append(node("p", "关联交易已永久删除，不再贡献余额、收支或预算；原账期仍保持已确认。"));
        else {
          f.append(
            node(
              "p",
              "当前真实交易 · " +
                labels[p.transaction.data.kind] +
                " · " +
                p.transaction.data.date +
                " " +
                p.transaction.data.minute,
            ),
          );
          for (const [side, leg] of [
            ["付款", p.transaction.data.from],
            ["收款", p.transaction.data.to],
          ])
            if (leg)
              f.append(node("p", side + " " + leg.amount + " · " + accounts.text(leg.endpoint)));
          f.append(button("查看 / 编辑关联真实交易", () => transactions.open(h.transaction_id)));
        }
      }
    }
    io.lock();
    io.drafts?.begin("finance-editor");
  }
  function operation() {
    const p = editor.current.period;
    if (!["due", "overdue"].includes(p.status)) throw new Error("该账期不能再次或提前确认。");
    const data = transactions.operation().data,
      e = editor.current.endpointContext[(data.from || data.to).endpoint] || accounts.endpoint((data.from || data.to).endpoint);
    if (!e) throw new Error("请明确选择同币种的有效账户。");
    const { type, ...transaction } = data;
    return {
      type: "confirm_bill",
      plan_id: p.plan_id,
      plan_version: p.plan_version,
      month: p.month,
      account_version: e.account.version,
      transaction,
    };
  }
  function reset() {
    billPeriods = null;
    billCursor = null;
    billFilter = null;
    $("bill-periods").replaceChildren();
    $("bill-page-info").textContent = "";
  }
  function lock() {
    document
      .querySelectorAll("#bill-filter input,#bill-filter select,#bill-filter button")
      .forEach((n) => (n.disabled = !io.session || io.busy || !!io.pending));
    $("bill-periods-next").disabled =
      !io.session || io.busy || !!io.pending || !billPeriods?.has_more;
  }
  function mount() {
    on("bill-filter", "submit", (e) => {
      e.preventDefault();
      return io.readView(() => loadBillPeriods(false));
    });
    on("bill-periods-next", "click", () => io.readView(() => loadBillPeriods(true)));
  }
  return { load: loadBillPeriods, open: openBillPeriod, operation, lock, reset, mount,
    restore: (r) => openBillPeriod(r.form.context.period.plan_id, r.form.context.period.month, r) };
}
