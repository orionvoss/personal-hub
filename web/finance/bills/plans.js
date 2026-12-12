import { $, node } from "/assets/shared/dom.js";
import { on } from "../ui.js";
import { field, moneyField, option, button } from "../forms.js";
import { labels } from "../presentation.js";
export function createBillPlans({ io, editor, accounts, showProcessed }) {
  let billPlans = null,
    cursors = [""],
    billDeleted = false;
  async function loadBillPlans(direction = 0) {
    const own = io.session;
    const pages = direction > 0 ? [...cursors, billPlans.next_after] : direction < 0 ? cursors.slice(0, -1) : [""];
    const deleted = direction ? billDeleted : $("bill-deleted").checked;
    if (direction) $("bill-deleted").checked = deleted;
    const q = new URLSearchParams({ limit: "25", include_deleted: String(deleted), after: pages.at(-1) });
    if (direction) q.set("at_sequence", billPlans.reference_sequence);
    try {
      const r = await io.api("/finance/bills?" + q);
      if (io.session !== own) return;
      if (direction && r.reference.today !== billPlans.reference.today) return loadBillPlans();
      cursors = pages;
      billDeleted = $("bill-deleted").checked = deleted;
      billPlans = r;
      io.reference = r.reference;
      $("bill-plans").replaceChildren();
      for (const s of r.plans) {
        const card = node("div");
        card.className = "card";
        const latest = s.data?.revisions.at(-1);
        card.append(
          node("strong", s.deleted ? "已删除计划" : latest.terms.name),
          node("small", "计划 ID " + s.id),
        );
        if (!s.deleted) {
          card.append(
            node(
              "p",
              (s.data.ended_on
                ? "已结束 · " + s.data.ended_on
                : "每月 " + latest.terms.day + " 日") +
                " · 默认自 " +
                latest.from_month +
                " 起 · 计划 " +
                latest.terms.amount +
                " " +
                latest.terms.currency +
                " · " +
                labels[latest.terms.kind],
            ),
            button("查看 / 编辑计划", () => editor.read((check) => openBill(s.id, undefined, check))),
          );
        }
        card.append(
          button("查看已处理期", () => showProcessed(s)),
        );
        $("bill-plans").append(card);
      }
      $("bill-plans").append(
        node(
          "p",
          "第 " + pages.length + " 页 · " + r.plans.length + " 个计划" + (r.has_more ? "，还有下一页。" : "，已到末页。"),
        ),
      );
    } catch (e) {
      if (io.session !== own) return;
      if (direction && e.code === "finance_refresh_required") return loadBillPlans();
      billPlans = null;
      $("bill-plans").replaceChildren(node("p", "计划查询失败，请读取第一页。"));
      throw e;
    }
  }
  async function openBill(id, restored, check) {
    const s = restored ? restored.snapshot : id ? (await io.api("/finance/entries/" + id)).finance : null;
    check?.();
    if (s?.deleted) throw new Error("计划已删除。");
    if (!editor.begin("bill", s, id ? "周期计划详情与编辑" : "新建周期计划")) return;
    const f = $("fields"),
      p = s?.data,
      r = p?.revisions.at(-1),
      t = r?.terms;
    f.append(
      node(
        "p",
        p?.ended_on
          ? "已结束。旧待处理仍可处理，规则不能恢复；删除会取消全部未处理期。"
          : "首期月份固定。修改规则与默认值从下一个自然月生效；本月和过去保留原计划信息。结束保留今天及以前待处理；删除取消全部未处理期，真实交易保留。",
      ),
    );
    field(f, "bill-name", "计划名称", t?.name || "").required = true;
    const first = field(
      f,
      "bill-first",
      "首期月份",
      p?.start_month || io.reference.today.slice(0, 7),
      "month",
    );
    first.required = true;
    if (s) first.dataset.immutable = "true";
    const day = field(f, "bill-day", "每月原始锚点日（1–31）", t?.day || 31, "number");
    day.min = "1";
    day.max = "31";
    day.step = "1";
    day.required = true;
    const kind = field(f, "bill-kind", "实际交易类型", "", "select");
    option(kind, "expense", "普通支出");
    option(kind, "income", "普通收入");
    kind.value = t?.kind || "expense";
    accounts.field(f, "bill-endpoint", "默认账户币种", t?.endpoint).required = true;
    moneyField(f, "bill-amount", "计划金额（最多八位有效小数）", t?.amount || "");
    field(f, "bill-until", "可选结束日期（包含当天）", r?.end_date || "", "date");
    field(f, "bill-category", "默认分类", t?.category || "其他");
    field(f, "bill-note", "默认备注", t?.note || "", "textarea");
    const budget = field(f, "bill-budget", "普通支出计入预算", "", "checkbox");
    budget.checked = t?.included_in_budget ?? true;
    editor.current.updateBudget = () => { budget.parentElement.hidden = kind.value !== "expense"; };
    kind.addEventListener("change", editor.current.updateBudget);
    editor.current.updateBudget();
    if (p?.ended_on) for (const control of f.querySelectorAll("input,select,textarea")) control.dataset.immutable = "true";
    if (p) {
      f.append(node("h3", "保留的规则版本"));
      for (const rev of p.revisions)
        f.append(
          node(
            "p",
            rev.from_month +
              " 起 · 每月 " +
              rev.terms.day +
              " 日 · " +
              rev.terms.amount +
              " " +
              rev.terms.currency +
              (rev.end_date ? " · 至 " + rev.end_date : ""),
          ),
        );
      if (!p.ended_on) {
        const end = button("结束计划", async () => {
          if (!editor.confirmAction(end, "确认结束（保留今天及以前待处理）")) return;
          await io.submit({ type: "end_bill" });
        });
        end.dataset.onlineAction = "";
        f.append(end);
      }
    }
    io.lock();
    editor.ready();
  }
  function operation() {
    const selected = $("bill-endpoint").value;
    const e = editor.current.endpointContext[selected] || accounts.endpoint(selected);
    if (!e) throw new Error("请选择有效的账户币种。");
    const terms = {
      name: $("bill-name").value,
      day: Number($("bill-day").value),
      kind: $("bill-kind").value,
      currency: e.currency,
      endpoint: e.id,
      amount: $("bill-amount").value,
      category: $("bill-category").value,
      note: $("bill-note").value,
      included_in_budget: $("bill-kind").value === "expense" && $("bill-budget").checked,
    };
    const op = {
      type: editor.current.snapshot ? "edit_bill" : "create_bill",
      terms,
      end_date: $("bill-until").value || null,
    };
    if (!editor.current.snapshot) op.start_month = $("bill-first").value;
    return op;
  }
  function reset() {
    billPlans = null;
    cursors = [""];
    billDeleted = $("bill-deleted").checked = false;
    $("bill-plans").replaceChildren();
  }
  function lock() {
    document
      .querySelectorAll("#bill-plans-filter input,#bill-plans-filter button")
      .forEach((n) => (n.disabled = !io.session || io.busy || !!io.pending));
    $("bill-plans-prev").parentElement.hidden = !billPlans || (cursors.length < 2 && !billPlans.has_more);
    $("bill-plans-prev").disabled = !billPlans || io.busy || !!io.pending || cursors.length < 2;
    $("bill-plans-next").disabled = !io.session || io.busy || !!io.pending || !billPlans?.has_more;
  }
  function mount() {
    on("new-bill", "click", () => openBill());
    on("bill-plans-filter", "submit", (e) => {
      e.preventDefault();
      return io.readView(() => loadBillPlans(false));
    });
    for (const [id, delta] of [["bill-plans-next", 1], ["bill-plans-prev", -1]])
      on(id, "click", async () => {
        await io.readView(() => loadBillPlans(delta));
        $("bill-plans").scrollIntoView({ block: "start" });
        $("bill-plans").querySelector("button")?.focus({ preventScroll: true });
      });
  }
  return { load: loadBillPlans, open: openBill, operation, lock, reset, mount,
    restore: (r) => openBill(r.snapshot?.id, r) };
}
