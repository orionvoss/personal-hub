import { $, node } from "/assets/shared/dom.js";
import { show, safe, on } from "./ui.js";
import { field, moneyField, option, selectCodes, button } from "./forms.js";
import { formatAmount, labels } from "./presentation.js";
import { entryDefaults, entryEndpointAvailable, rememberEntryPreference } from "./entry-defaults.js";
export function createTransactions({ io, editor, accounts }) {
  let categories = [],
    offset = 0,
    stamp = null,
    history = null,
    readingLabel = "",
    activeFilter = null,
    openTicket = 0;
  function buildFilterQuery() {
    const q = new URLSearchParams({ limit: "25" });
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
    return q;
  }
  function filterQuery() {
    activeFilter ??= buildFilterQuery();
    const q = new URLSearchParams(activeFilter);
    q.set("offset", String(offset));
    if (stamp !== null) q.set("at_sequence", String(stamp));
    return q;
  }
  function transactionReturnFocus(id) {
    const edit = id && $("transactions").querySelector(`[data-edit-transaction="${CSS.escape(id)}"]`);
    return edit?.getClientRects().length && !edit.disabled ? edit : $("new-transaction");
  }
  function renderReading() {
    const daily = $("daily");
    daily.replaceChildren();
    if (!history || !$("history-reading-details").open) return;
    const { reference, daily: totals } = history;
    daily.append(node("p", "记账参考日期 " + reference.today + " · " + reference.time_zone +
      " · " + readingLabel + " · 读取序号 " + stamp + "；并发变更后须刷新。"));
    if (!totals.length) {
      daily.append(node("p", "此范围没有可汇总的收支。"));
      return;
    }
    const list = node("ul");
    for (const { date, currencies } of totals) {
      const row = node("li", date);
      for (const { currency, income, expense } of currencies) {
        const summary = [currency];
        if (income) summary.push("收入 " + formatAmount(income.exact));
        if (expense) summary.push("支出 " + formatAmount(expense.exact));
        row.append(document.createTextNode(" · " + summary.join(" ")));
      }
      list.append(row);
    }
    daily.append(list);
  }
  async function loadHistory(prepareDirectory) {
    const own = io.session;
    const r = await io.api("/finance/transactions?" + filterQuery(), "GET", undefined, own);
    if (own !== io.session) return;
    safe(r.reference_sequence);
    const directory = prepareDirectory?.(r.reference_sequence);
    if (r.transactions.length && directory) await directory;
    if (own !== io.session) return;
    stamp = r.reference_sequence;
    history = r;
    readingLabel = io.cacheLabel("每日合计");
    io.reference = r.reference;
    $("page-info").textContent =
      "第 " +
      (offset / 25 + 1) +
      " 页 · 共 " +
      r.total +
      " 笔";
    $("transactions").replaceChildren();
    renderReading();
    let date = null, day = null;
    for (const s of r.transactions) {
      safe(s.version);
      const t = s.data;
      if (date !== t.date) {
        date = t.date;
        day = node("section", undefined, "transaction-day");
        const heading = node("h3");
        const time = node("time", date);
        time.dateTime = date;
        heading.append(time);
        day.append(heading);
        $("transactions").append(day);
      }
      const card = node("div");
      card.className = "transaction-row";
      card.dataset.kind = t.kind;
      const main = node("span", undefined, "transaction-main"),
        amounts = node("span", undefined, "transaction-amounts");
      main.append(
        node("strong", t.category || labels[t.kind]),
        node("small", [labels[t.kind], t.minute, t.note].filter(Boolean).join(" · ")),
      );
      for (const k of ["from", "to"])
        if (t[k]) {
          const { amount, endpoint } = t[k];
          const account = accounts.endpoint(endpoint);
          const value = (k === "from" ? "−" : "+") + formatAmount(amount);
          const leg = node("span");
          leg.append(
            node("bdi", account ? value + "\u00a0" + account.currency : value),
            node("small", account?.account.data.name ?? endpoint),
          );
          amounts.append(leg);
        }
      const edit = button("", () => openTransaction(s.id, undefined, {
        returnFocus: () => transactionReturnFocus(s.id),
      }));
      edit.dataset.editTransaction = s.id;
      edit.title = "查看 / 编辑";
      edit.append(main, amounts);
      card.append(edit);
      if (t.kind !== "adjustment") card.append(button("再记一笔", () => openTransaction(s.id, undefined, { reused: true })));
      day.append(card);
    }
    if (!r.total) $("transactions").append(node("p", "没有符合当前筛选的账单。"));
    io.lock();
    if (!r.transactions.length) await directory;
  }
  function transactionFields(t, { fresh = false, reused = false } = {}) {
    const f = $("fields"),
      kind = field(f, "kind", "类型", "", "select");
    for (const [k, l] of Object.entries(labels)) if (k !== "adjustment") option(kind, k, l);
    kind.value = t?.kind || "expense";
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
      moneyField(box, k + "-amount", l + "实际金额", t?.[k]?.amount || "");
      accounts.field(box, k + "-endpoint", l + "账户币种", t?.[k]?.endpoint);
    }
    const basics = node("div", undefined, "grid");
    const date = field(basics, "date", "业务日期", t?.date ?? io.reference.today, "date");
    date.max = io.reference.today;
    date.required = true;
    field(basics, "category-value", "分类（建议或自定义）", t?.category ?? "其他").setAttribute(
      "list",
      "suggestions",
    );
    f.append(basics);
    const suggestions = node("datalist");
    suggestions.id = "suggestions";
    for (const x of new Set([...categories, "餐饮", "交通", "购物", "居住", "工资", "其他"]))
      option(suggestions, x, x);
    f.append(suggestions);
    const options = node("details", undefined, "finance-editor-options");
    options.append(node("summary", "时间、备注与预算设置"));
    options.open = !fresh || !!t?.note || t?.included_in_budget === false;
    f.append(options);
    field(options, "minute", "分钟时间（与业务日期分开）", t?.minute || "12:00", "time").required = true;
    field(options, "note-value", "备注", t?.note || "", "textarea");
    const budget = field(options, "budget-flag", "计入预算（只适用于普通支出）", "", "checkbox");
    budget.checked = t?.included_in_budget ?? true;
    const guidance = node("p", fresh
      ? (reused ? "正在再记一笔：仅复用类型、可用账户币种、分类和预算设置。金额与备注已清空。" : "账户币种沿用本浏览器同类型的上次成功录入；请填写本次实际金额。") +
        (t.date ? "业务日期已设为 " + t.date + "，保存前请核对。" : "离线参考日期已过期，请明确填写业务日期；联网后核对。")
      : "核对金额、账户与业务日期后保存。",
      "entry-guidance");
    guidance.append(document.createTextNode(" Ctrl/Cmd + Enter 保存；Tab 移到下一项。"));
    f.append(guidance);
    const automaticEndpoints = new Map(), accountNotice = node("p", "", "entry-guidance");
    accountNotice.hidden = true;
    accountNotice.setAttribute("role", "status");
    f.append(accountNotice);
    for (const side of ["from", "to"]) {
      const select = $(side + "-endpoint");
      if (fresh && select.value) automaticEndpoints.set(side, select.value);
      select.addEventListener("change", () => automaticEndpoints.delete(side));
    }
    function checkAutomaticEndpoints() {
      let cleared = false;
      for (const [side, id] of automaticEndpoints) {
        const select = $(side + "-endpoint");
        if (select.value !== id) automaticEndpoints.delete(side);
        else if (!entryEndpointAvailable(accounts.endpoint(id), date.value, io.reference.today)) {
          select.value = "";
          automaticEndpoints.delete(side);
          cleared = true;
        }
      }
      if (cleared) {
        accountNotice.textContent = "业务日期变化，已清空当日不可用的默认账户币种。已输入金额保留，请核对日期并重新选择账户。";
        accountNotice.hidden = false;
      }
    }
    date.addEventListener("input", checkAutomaticEndpoints);
    date.addEventListener("change", checkAutomaticEndpoints);
    function roles() {
      $("from-box").hidden = kind.value === "income";
      $("to-box").hidden = kind.value === "expense";
      $("from-amount").required = kind.value !== "income";
      $("to-amount").required = kind.value !== "expense";
      $("from-endpoint").required = kind.value !== "income";
      $("to-endpoint").required = kind.value !== "expense";
    }
    kind.addEventListener("change", () => {
      if (fresh) {
        const defaults = entryDefaults({ generation: io.session.generation, reference: io.reference,
          offline: io.session.offline, endpoint: accounts.endpoint, selectedDate: date.value, kind: kind.value });
        automaticEndpoints.clear();
        for (const side of ["from", "to"]) {
          $(side + "-endpoint").value = defaults[side]?.endpoint || "";
          if (defaults[side]?.endpoint) automaticEndpoints.set(side, defaults[side].endpoint);
          $(side + "-amount").value = "";
        }
      }
      roles();
      if (fresh) $(kind.value === "income" ? "to-amount" : "from-amount").focus();
    });
    roles();
  }
  async function openTransaction(id, restored, { reused = false, returnFocus } = {}) {
    if (!io.session || io.busy || io.pending || io.preparing || io.session.syncing) return;
    const own = io.session, ticket = ++openTicket, previous = editor.current;
    io.preparing = true;
    io.lock();
    try {
      // Refresh available accounts and the server's reference date before choosing defaults.
      if (!restored && !own.offline) await accounts.load();
      const result = restored ? null : id ? await io.api("/finance/entries/" + id) : null,
        snapshot = restored ? restored.snapshot : result?.finance;
      if (ticket !== openTicket || own !== io.session || previous !== editor.current) return;
      if (result?.reference) io.reference = result.reference;
      if (snapshot?.data.kind === "adjustment") {
        if (reused) throw new Error("余额调整须重新核对当前余额，不能复用为交易。");
        return await openAdjust(snapshot, (snapshot.data.from || snapshot.data.to).endpoint, undefined, returnFocus);
      }
      const fresh = !restored && (!id || reused);
      const title = reused ? "再记一笔 · 请核对后保存" : id ? "编辑账单（整笔）" : "记一笔";
      if (!editor.begin("transaction", reused ? null : snapshot, title, returnFocus)) return;
      const values = fresh ? entryDefaults({ generation: own.generation, reference: io.reference,
        offline: own.offline, endpoint: accounts.endpoint, source: reused ? snapshot.data : null }) : snapshot?.data;
      transactionFields(values, { fresh, reused });
      io.drafts?.begin("finance-editor");
    } finally {
      if (own === io.session) {
        io.preparing = false;
        io.lock();
      }
    }
    if (!restored && editor.current?.mode === "transaction")
      $($("kind").value === "income" ? "to-amount" : "from-amount").focus();
  }
  async function openAdjust(snapshot, id, restored, returnFocus) {
    const e = restored?.form.context.endpointContext[id] || accounts.endpoint(id);
    if (!e) throw new Error("请刷新账户清单。");
    const current = restored ? {finance: {version: restored.form.context.accountVersion}, balances: {[id]: {exact: restored.form.context.expected}}} : await io.api("/finance/entries/" + e.account.id);
    const b = current.balances?.[id];
    if (!b) throw new Error(io.session.offline ? "此账户的精确余额未缓存，不能离线发起调整。已保存的调整草稿仍可恢复。" : "起始日期之前余额未知，不能调整。");
    if (!editor.begin("adjust", snapshot, "专用余额调整 · " + accounts.text(id), returnFocus)) return;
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
    const locked = !io.session || io.accessing || io.busy || !!io.pending || !!io.completion;
    document
      .querySelectorAll("#filters input,#filters select,#filters button")
      .forEach((n) => (n.disabled = locked));
    $("toggle-history-filters").disabled = locked;
    $("previous").parentElement.hidden = !history || (!offset && !history.has_more);
    $("previous").disabled = io.busy || !!io.pending || offset === 0;
    $("next").disabled = io.busy || !!io.pending || !history?.has_more;
  }
  function reset() {
    openTicket++;
    history = null;
    $("transactions").replaceChildren();
    $("daily").replaceChildren();
    $("page-info").textContent = "";
  }
  function first(readiness) {
    offset = 0;
    stamp = null;
    return loadHistory(readiness);
  }
  function mount() {
    selectCodes($("currency"));
    on("new-transaction", "click", () => openTransaction(undefined, undefined, { returnFocus: transactionReturnFocus }));
    const filters = $("filters");
    on("reset-filters", "click", () => {
      filters.reset();
      filters.requestSubmit();
    });
    on("toggle-history-filters", "click", (event) => {
      const expanded = filters.hidden;
      filters.hidden = !expanded;
      event.currentTarget.setAttribute("aria-expanded", String(expanded));
    });
    on("history-reading-details", "toggle", renderReading);
    on("filters", "submit", async (e) => {
      e.preventDefault();
      if (!io.session || io.busy || io.pending) return;
      activeFilter = buildFilterQuery();
      offset = 0;
      stamp = null;
      const own = io.session;
      await page(0);
      if (own !== io.session) return;
      filters.hidden = true;
      const toggle = $("toggle-history-filters");
      toggle.setAttribute("aria-expanded", "false");
      const filtered = [...activeFilter.keys()].some((k) => !["types", "limit"].includes(k))
        || document.querySelectorAll('[name="types"]:not(:checked)').length > 0;
      toggle.textContent = filtered ? "筛选（已启用）" : "筛选";
      toggle.toggleAttribute("data-active", filtered);
      toggle.focus();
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
    remember: (data) => rememberEntryPreference(io.session?.generation, data, accounts.endpoint),
  };
}
