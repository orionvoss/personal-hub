import { $, node } from "/assets/shared/dom.js";
import { show, safe, on } from "./ui.js";
import { field, moneyField, option, selectCodes, button } from "./forms.js";
import { formatAmount, labels } from "./presentation.js";
export function createTransactions({ io, editor, accounts }) {
  let categories = [],
    offset = 0,
    stamp = null,
    history = null,
    activeFilter = null;
  function buildFilterQuery() {
    const q = new URLSearchParams({ limit: "25", offset: String(offset) });
    for (const [id, key] of [
      ["start", "start_date"],
      ["end", "end_date"],
      ["note", "note"],
      ["account-filter", "account"],
    ])
      if ($(id).value) q.set(key, $(id).value);
    if ($("category").value !== "__all__") q.set("category", $("category").value.slice(2));
    const types = [...document.querySelectorAll('[name="types"]:checked')].map((n) => n.value);
    q.set("types", types.join(",") || "none");
    if ($("minimum").value || $("maximum").value) {
      q.set("currency", $("currency").value);
      if ($("amount-mode").value === "exact") {
        if ($("minimum").value) q.set("exact_amount", $("minimum").value);
        else throw new Error("请填写精确金额。");
      } else {
        if ($("minimum").value) q.set("min_amount", $("minimum").value);
        if ($("maximum").value) q.set("max_amount", $("maximum").value);
      }
    }
    if (stamp !== null) q.set("at_sequence", String(stamp));
    return q;
  }
  function filterQuery() {
    if (stamp === null) activeFilter = buildFilterQuery();
    const q = new URLSearchParams(activeFilter);
    q.set("offset", String(offset));
    if (stamp !== null) q.set("at_sequence", String(stamp));
    else q.delete("at_sequence");
    return q;
  }
  async function loadHistory() {
    const r = await io.api("/finance/transactions?" + filterQuery());
    safe(r.reference_sequence);
    stamp = r.reference_sequence;
    history = r;
    io.reference = r.reference;
    $("page-info").textContent =
      "第 " +
      (offset / 25 + 1) +
      " 页 · 共 " +
      r.total +
      " 笔 · 每日合计覆盖全部匹配记录";
    $("transactions").replaceChildren();
    $("daily").textContent = "记账参考日期 " + r.reference.today + " · " + r.reference.time_zone + " · " + io.cacheLabel("每日合计") + " · 读取序号 " + stamp + "；并发变更后须刷新。";
    let date = null;
    for (const s of r.transactions) {
      safe(s.version);
      const t = s.data;
      if (date !== t.date) {
        date = t.date;
        const d = r.daily.find((d) => d.date === date);
        let title = date;
        for (const c of d?.currencies || []) {
          title += " · " + c.currency;
          if (c.income) title += " 收入 " + formatAmount(c.income.exact);
          if (c.expense) title += " 支出 " + formatAmount(c.expense.exact);
        }
        $("transactions").append(node("h3", title));
      }
      const card = node("div");
      card.className = "card transaction-row";
      card.dataset.kind = t.kind;
      const main = node("div", undefined, "transaction-main"),
        amounts = node("div", undefined, "transaction-amounts");
      main.append(
        node("strong", t.category || labels[t.kind]),
        node("small", labels[t.kind] + " · " + t.minute),
        node("p", t.note),
      );
      for (const k of ["from", "to"])
        if (t[k]) {
          const amount = node("span", (k === "from" ? "− " : "+ ") + formatAmount(t[k].amount));
          amount.append(node("small", accounts.text(t[k].endpoint)));
          amounts.append(amount);
        }
      card.append(
        main, amounts, button("查看 / 编辑", () => openTransaction(s.id)),
      );
      $("transactions").append(card);
    }
    if (!r.total) $("transactions").append(node("p", "没有符合当前筛选的账单。"));
    io.lock();
  }
  function transactionFields(t) {
    const f = $("fields"),
      kind = field(f, "kind", "类型", "", "select");
    for (const [k, l] of Object.entries(labels)) if (k !== "adjustment") option(kind, k, l);
    kind.value = t?.kind || "expense";
    const date = field(f, "date", "业务日期", t?.date || io.reference.today, "date");
    date.max = io.reference.today;
    date.required = true;
    field(f, "minute", "分钟时间（与业务日期分开）", t?.minute || "12:00", "time").required = true;
    const legs = node("div");
    legs.className = "grid";
    f.append(legs);
    for (const [k, l] of [
      ["from", "付款"],
      ["to", "收款"],
    ]) {
      const box = node("div");
      box.id = k + "-box";
      legs.append(box);
      accounts.field(box, k + "-endpoint", l + "账户币种", t?.[k]?.endpoint);
      moneyField(box, k + "-amount", l + "实际金额", t?.[k]?.amount || "");
    }
    field(f, "category-value", "分类（建议或自定义）", t?.category || "其他").setAttribute(
      "list",
      "suggestions",
    );
    const suggestions = node("datalist");
    suggestions.id = "suggestions";
    for (const x of new Set([...categories, "餐饮", "交通", "购物", "居住", "工资", "其他"]))
      option(suggestions, x, x);
    f.append(suggestions);
    const options = node("details", undefined, "finance-editor-options");
    options.append(node("summary", "备注与预算设置"));
    options.open = !!t?.note || t?.included_in_budget === false;
    f.append(options);
    field(options, "note-value", "备注", t?.note || "", "textarea");
    const budget = field(options, "budget-flag", "计入预算（只适用于普通支出）", "", "checkbox");
    budget.checked = t?.included_in_budget ?? true;
    function roles() {
      $("from-box").hidden = kind.value === "income";
      $("to-box").hidden = kind.value === "expense";
      $("from-amount").required = kind.value !== "income";
      $("to-amount").required = kind.value !== "expense";
      $("from-endpoint").required = kind.value !== "income";
      $("to-endpoint").required = kind.value !== "expense";
    }
    kind.addEventListener("change", roles);
    roles();
  }
  async function openTransaction(id, restored) {
    const snapshot = restored ? restored.snapshot : id ? (await io.api("/finance/entries/" + id)).finance : null;
    if (snapshot?.data.kind === "adjustment") {
      const t = snapshot.data;
      return openAdjust(snapshot, (t.from || t.to).endpoint);
    }
    if (!editor.begin("transaction", snapshot, id ? "编辑账单（整笔）" : "记一笔")) return;
    transactionFields(snapshot?.data);
    io.lock();
    io.drafts?.begin("finance-editor");
  }
  async function openAdjust(snapshot, id, restored) {
    const e = restored?.form.context.endpointContext[id] || accounts.endpoint(id);
    if (!e) throw new Error("请刷新账户清单。");
    const current = restored ? {finance: {version: restored.form.context.accountVersion}, balances: {[id]: {exact: restored.form.context.expected}}} : await io.api("/finance/entries/" + e.account.id);
    const b = current.balances?.[id];
    if (!b) throw new Error(io.session.offline ? "此账户的精确余额未缓存，不能离线发起调整。已保存的调整草稿仍可恢复。" : "起始日期之前余额未知，不能调整。");
    if (!editor.begin("adjust", snapshot, "专用余额调整 · " + accounts.text(id))) return;
    editor.current.endpoint = id;
    editor.current.accountVersion = current.finance.version;
    editor.current.expected = b.exact;
    editor.current.endpointContext[id] = structuredClone(e);
    const selector = accounts.field(
      $("fields"),
      "adjust-endpoint",
      "调整账户币种（更换后重新核对目标余额）",
      id,
    );
    selector.addEventListener("change", (event) => {
      event.stopPropagation();
      const next = selector.value;
      // Preserve this draft's endpoint/balance pair until the next account has been read.
      selector.value = id;
      if (!next || next === id || io.preparing || io.busy || io.pending) return;
      io.drafts?.autoSave("finance-editor");
      io.preparing = true;
      io.lock();
      openAdjust(snapshot, next).catch(show).finally(() => { io.preparing = false; io.lock(); });
    });
    $("fields").append(
      node(
        "p",
        "基准精确余额 " +
          b.exact +
          "；保存漏记补记差额，不进入收支或预算。账户设置和余额会在同一事务再次核对。",
      ),
    );
    moneyField($("fields"), "target", "目标余额（可负）", b.exact);
    const date = field(
      $("fields"),
      "date",
      "业务日期",
      snapshot?.data.date || io.reference.today,
      "date",
    );
    date.max = io.reference.today;
    date.required = true;
    field($("fields"), "minute", "分钟时间", snapshot?.data.minute || "12:00", "time").required =
      true;
    field($("fields"), "note-value", "备注", snapshot?.data.note || "", "textarea");
    io.lock();
    io.drafts?.begin("finance-editor");
  }
  async function page(delta) {
    if (io.busy || io.pending) return;
    const own = io.session;
    const prior = offset;
    io.busy = true;
    io.lock();
    offset += delta;
    try {
      await loadHistory();
    } catch (e) {
      if (own !== io.session) return;
      offset = prior;
      history = null;
      $("transactions").replaceChildren();
      $("daily").textContent = "";
      $("page-info").textContent = "查询失败，未显示旧明细或不完整合计。请修正条件或刷新第一页。";
      throw e;
    } finally {
      if (own === io.session) {
        io.busy = false;
        io.lock();
      }
    }
  }
  function setCategories(list) {
    categories = list;
    const previous = $("category").value;
    $("category").replaceChildren();
    option($("category"), "__all__", "全部");
    for (const c of categories) option($("category"), "v:" + c, c || "未分类");
    $("category").value = [...$("category").options].some((o) => o.value === previous)
      ? previous
      : "__all__";
  }
  function operation() {
    const editing = editor.current;
    if (editing.mode === "adjust")
      return {
        type: "adjust",
        endpoint: editing.endpoint,
        account_version: editing.accountVersion,
        expected_balance: editing.expected,
        target_balance: $("target").value,
        date: $("date").value,
        minute: $("minute").value,
        note: $("note-value").value,
      };
    const kind = $("kind").value;
    return {
      type: "put",
      data: {
        type: "transaction",
        kind,
        date: $("date").value,
        minute: $("minute").value,
        from:
          kind === "income"
            ? null
            : { endpoint: $("from-endpoint").value, amount: $("from-amount").value },
        to:
          kind === "expense"
            ? null
            : { endpoint: $("to-endpoint").value, amount: $("to-amount").value },
        category: $("category-value").value,
        note: $("note-value").value,
        included_in_budget: $("budget-flag").checked,
      },
    };
  }
  function lock() {
    document
      .querySelectorAll("#filters input,#filters select,#filters button")
      .forEach((n) => (n.disabled = !io.session || io.busy || !!io.pending));
    $("previous").disabled = io.busy || !!io.pending || offset === 0;
    $("next").disabled = io.busy || !!io.pending || !history?.has_more;
  }
  function reset() {
    history = null;
    $("transactions").replaceChildren();
    $("daily").replaceChildren();
    $("page-info").textContent = "";
  }
  function first() {
    offset = 0;
    stamp = null;
    return loadHistory();
  }
  function mount() {
    selectCodes($("currency"));
    on("new-transaction", "click", () => openTransaction());
    on("filters", "submit", async (e) => {
      e.preventDefault();
      if (io.busy || io.pending) return;
      offset = 0;
      stamp = null;
      await page(0);
    });
    on("next", "click", () => page(25));
    on("previous", "click", () => page(-25));
  }
  return {
    open: openTransaction,
    openAdjust,
    restore: (r) => r.form.mode === "adjust" ? openAdjust(r.snapshot, r.form.context.endpoint, r) : openTransaction(r.snapshot?.id, r),
    fields: transactionFields,
    operation,
    setCategories,
    first,
    lock,
    reset,
    mount,
  };
}
