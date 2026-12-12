import { $, node } from "/assets/shared/dom.js";
import { on } from "../ui.js";
import { button } from "../forms.js";
import { labels } from "../presentation.js";
export function createBillPeriods({ io, editor, accounts, transactions }) {
  let billPeriods = null,
    cursors = [null],
    billFilter = null;
  const billLabels = {
    future: "未来计划",
    due: "今天到期",
    overdue: "逾期待处理",
    skipped: "已跳过",
    confirmed: "已确认",
    transaction_deleted: "已确认／交易已删除",
  };
  function populatePlans(selected, extra) {
    const select = $("bill-plan-id");
    const plans = new Map();
    for (const plan of io.session.state.values())
      if (plan.kind === "bill_plan") plans.set(plan.id, plan);
    if (extra) plans.set(extra.id, extra);
    const names = new Set(), duplicates = new Set();
    for (const plan of plans.values()) {
      const name = plan.data?.revisions.at(-1).terms.name;
      if (names.has(name)) duplicates.add(name);
      names.add(name);
    }
    const options = [];
    for (const plan of plans.values()) {
      const name = plan.data?.revisions.at(-1).terms.name;
      const suffix = !name || duplicates.has(name) ? " · " + plan.id : "";
      const label = (name || "已删除计划") + (plan.data?.ended_on ? "（已结束）" : "") + suffix;
      options.push(new Option(label, plan.id));
    }
    options.sort((a, b) => a.text.localeCompare(b.text, "zh"));
    select.replaceChildren(new Option("全部计划", ""), ...options);
    if (selected && !plans.has(selected)) select.append(new Option("历史计划 · " + selected, selected));
    select.value = selected;
  }
  function showProcessed(plan) {
    return io.readView(async () => {
      if (![...$("bill-plan-id").options].some((option) => option.value === plan.id))
        populatePlans(plan.id, plan);
      $("bill-plan-id").value = plan.id;
      $("bill-status").value = "processed";
      $("bill-start").value = $("bill-end").value = "";
      await loadBillPeriods(0, plan);
    });
  }
  async function loadBillPeriods(direction = 0, extra) {
    const own = io.session;
    const pages = direction > 0 ? [...cursors, billPeriods.next] : direction < 0 ? cursors.slice(0, -1) : [null];
    const filter = direction ? billFilter : { status: $("bill-status").value };
    const fields = [["plan_id", "bill-plan-id"], ["start_date", "bill-start"], ["end_date", "bill-end"]];
    if (!direction) for (const [key, id] of fields) if ($(id).value) filter[key] = $(id).value;
    const q = new URLSearchParams({ ...filter, limit: "25" });
    if (direction) {
      const cursor = pages.at(-1);
      if (cursor) {
        q.set("after_date", cursor.after_date);
        q.set("after_id", cursor.after_id);
      }
      q.set("at_sequence", billPeriods.reference_sequence);
      q.set("at_today", billPeriods.reference.today);
    }
    try {
      const r = await io.api("/finance/bill-periods?" + q);
      if (own !== io.session) return;
      billPeriods = r;
      billFilter = filter;
      cursors = pages;
      io.reference = r.reference;
      if (!direction) populatePlans(filter.plan_id || "", extra);
      $("bill-status").value = filter.status;
      for (const [key, id] of fields) $(id).value = filter[key] || "";
      $("bill-applied").textContent = $("bill-plan-id").selectedOptions[0].text + " · " + $("bill-status").selectedOptions[0].text;
      $("bill-clear").hidden = !filter.plan_id;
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
        card.append(button(["due", "overdue"].includes(p.status) ? "确认入账…" : "查看详情", () =>
          editor.read((check) => openBillPeriod(p.plan_id, p.month, undefined, check))));
        $("bill-periods").append(card);
      }
      const range = filter.start_date || filter.end_date
        ? " · 到期 " + (filter.start_date || "不限") + " 至 " + (filter.end_date || "不限") : "";
      $("bill-page-info").textContent = "第 " + pages.length + " 页 · " + r.periods.length + " 期" +
        (r.has_more ? " · 还有下一页" : " · 末页") + " · 参考日期 " + r.reference.today + range;
      if (!r.periods.length) $("bill-periods").append(node("p", "此范围没有账期。"));
      if (!$("bills").hidden && (direction || extra)) {
        $("bill-applied").focus({ preventScroll: true });
        $("bill-applied").scrollIntoView({ block: "start" });
      }
    } catch (e) {
      if (own !== io.session) return;
      if (direction && e.code === "finance_refresh_required") {
        $("bill-status").value = filter.status;
        for (const [key, id] of fields) $(id).value = filter[key] || "";
        return loadBillPeriods();
      }
      billPeriods = null;
      $("bill-applied").textContent = "";
      $("bill-clear").hidden = !$("bill-plan-id").value;
      $("bill-periods").replaceChildren();
      $("bill-page-info").textContent = "账期查询失败，请读取第一页；未显示旧结果。";
      throw e;
    }
  }
  async function openBillPeriod(id, month, restored, check) {
    const r = restored ? {period: restored.form.context.period, reference: restored.form.reference} : await io.api("/finance/bills/" + id + "/periods/" + month),
      p = r.period;
    check?.();
    if (!restored && !io.session.offline && ["due", "overdue"].includes(p.status) && accounts.sequence !== r.reference_sequence) {
      await accounts.load(check, true);
      check();
    }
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
        if (!editor.confirmAction(skip, "确认跳过（不能撤销）")) return;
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
    editor.ready();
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
    cursors = [null];
    $("bill-filter").reset();
    $("bill-filter").querySelector("details").open = false;
    $("bill-plan-id").replaceChildren(new Option("全部计划", ""));
    $("bill-applied").textContent = "";
    $("bill-clear").hidden = true;
    billFilter = null;
    $("bill-periods").replaceChildren();
    $("bill-page-info").textContent = "";
  }
  function lock() {
    document
      .querySelectorAll("#bill-filter input,#bill-filter select,#bill-filter button")
      .forEach((n) => (n.disabled = !io.session || io.busy || !!io.pending));
    $("bill-clear").disabled = !io.session || io.accessing || io.busy || !!io.pending || !!io.completion;
    $("bill-periods-prev").disabled = !billPeriods || io.busy || !!io.pending || cursors.length < 2;
    $("bill-periods-next").disabled =
      !io.session || io.busy || !!io.pending || !billPeriods?.has_more;
  }
  function mount() {
    on("bill-filter", "submit", (e) => {
      e.preventDefault();
      return io.readView(() => loadBillPeriods(false));
    });
    on("bill-clear", "click", () => {
      $("bill-plan-id").value = "";
      return io.readView(() => loadBillPeriods());
    });
    for (const [id, delta] of [["bill-periods-next", 1], ["bill-periods-prev", -1]])
      on(id, "click", () => io.readView(() => loadBillPeriods(delta)));
  }
  return { showProcessed, load: loadBillPeriods, open: openBillPeriod, operation, lock, reset, mount,
    restore: (r) => openBillPeriod(r.form.context.period.plan_id, r.form.context.period.month, r) };
}
