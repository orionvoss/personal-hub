import { $, node } from "/assets/shared/dom.js";
import { transactionLines } from "./reference.js";
import { show, safe, on, status, readMessage } from "./ui.js";
import { field, moneyField, option, selectCodes, button } from "./forms.js";
import { formatAmount, labels } from "./presentation.js";
import { entryDefaults, entryEndpointAvailable, rememberEntryPreference } from "./entry-defaults.js";
export function createTransactions({ io, editor, accounts }) {
  let categories = [],
    offset = 0,
    stamp = null,
    history = null,
    readingLabel = "",
    activeFilter = null, defaults, prepareDirectory;
  const filtered = () => activeFilter.toString() !== defaults.toString();
  function renderFilters() {
    const q = activeFilter, area = $("active-filters"), toggle = $("toggle-history-filters");
    area.replaceChildren();
    toggle.textContent = filtered() ? "筛选（已启用）" : "筛选";
    toggle.toggleAttribute("data-active", filtered());
    if (!filtered()) return;
    function chip(text, ...keys) {
      const remove = button(text + " ×", () => {
        const next = new URLSearchParams(q);
        for (const key of keys) {
          if (defaults.has(key)) next.set(key, defaults.get(key));
          else next.delete(key);
        }
        return apply(next);
      });
      remove.setAttribute("aria-label", "移除" + text);
      area.append(remove);
    }
    if (q.has("start_date") || q.has("end_date"))
      chip((q.get("start_date") || "不限") + " 至 " + (q.get("end_date") || "不限"), "start_date", "end_date");
    if (q.has("account")) chip("账户 " + (accounts.name(q.get("account")) || "原账户"), "account");
    if (q.has("category")) chip("分类 " + (q.get("category") || "未分类"), "category");
    if (q.has("note")) chip("备注 " + q.get("note"), "note");
    if (q.has("currency"))
      chip(q.get("currency") + " " + (q.get("exact_amount") ??
        (q.get("min_amount") || "不限") + " 至 " + (q.get("max_amount") || "不限")),
        "currency", "min_amount", "max_amount", "exact_amount");
    if (q.get("types") !== defaults.get("types"))
      chip("类型 " + (q.get("types") === "none" ? "未选择" : q.get("types").split(",").map((k) => labels[k]).join("、")), "types");
    area.append(button("清除全部", () => apply(defaults)));
  }
  async function apply(candidate) {
    const own = io.session;
    await io.readView(() => loadHistory(candidate));
    if (own !== io.session || activeFilter !== candidate) return;
    restoreFilters(activeFilter);
    $("filters").hidden = true;
    const toggle = $("toggle-history-filters");
    toggle.setAttribute("aria-expanded", "false");
    status(io.cacheLabel(filtered() ? "已应用流水筛选" : "已恢复全部流水"));
    toggle.focus();
  }
  const filterFields = [
    ["start", "start_date"],
    ["end", "end_date"],
    ["note", "note"],
    ["account-filter", "account"],
  ];
  function buildFilterQuery() {
    const q = new URLSearchParams({ limit: "25" });
    for (const [id, key] of filterFields)
      if ($(id).value) q.set(key, $(id).value);
    if ($("category").value !== "__all__") q.set("category", $("category").value.slice(2));
    const types = [...document.querySelectorAll('[name="types"]:checked')].map((n) => n.value);
    q.set("types", types.join(",") || "none");
    if ($("amount-mode").value === "exact" || $("minimum").value || $("maximum").value) {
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
  function restoreFilters(q) {
    $("filters").reset();
    // A directory refresh can remove an option still used by the list.
    const account = q.get("account"), category = q.get("category");
    if (account && ![...$("account-filter").options].some((o) => o.value === account))
      option($("account-filter"), account, "原账户 · " + account);
    if (category !== null && ![...$("category").options].some((o) => o.value === "v:" + category))
      option($("category"), "v:" + category, category || "未分类");
    for (const [id, key] of filterFields) $(id).value = q.get(key) ?? "";
    $("category").value = q.has("category") ? "v:" + q.get("category") : "__all__";
    $("currency").value = q.get("currency") ?? "CNY";
    $("amount-mode").value = q.has("exact_amount") ? "exact" : "range";
    $("minimum").value = q.get("exact_amount") ?? q.get("min_amount") ?? "";
    $("maximum").value = q.get("max_amount") ?? "";
    const types = q.get("types").split(",");
    for (const box of document.querySelectorAll('[name="types"]')) box.checked = types.includes(box.value);
    updateAmountMode();
  }
  function updateAmountMode() {
    $("maximum").parentElement.hidden = $("amount-mode").value === "exact";
  }
  function transactionReturnFocus(id, index) {
    const edit = id && $("transactions").querySelector(`[data-edit-transaction="${CSS.escape(id)}"]`);
    if (edit?.getClientRects().length && !edit.disabled) return edit;
    if (index === undefined) return $("new-transaction");
    const rows = $("transactions").querySelectorAll("[data-edit-transaction]");
    return rows[Math.min(index, rows.length - 1)] || $("new-transaction");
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
  function unavailable() {
    if (history) return;
    const offline = io.session?.offline;
    $("transactions").replaceChildren(node("p", offline ? "当前离线，此范围未缓存。" : "流水查询失败。"),
      button(offline ? "重新连接" : "重新读取", () => offline ? io.reconnectOnline() : io.refresh()));
  }
  async function loadHistory(filter = activeFilter, start = 0, sequence = null, retry = true) {
    const own = io.session;
    const q = new URLSearchParams(filter);
    q.set("offset", String(sequence === null ? 0 : start));
    if (sequence !== null) q.set("at_sequence", String(sequence));
    let r;
    try {
      r = await io.api("/finance/transactions?" + q, "GET", undefined, own);
    } catch (error) {
      if (own !== io.session) return;
      if (retry && sequence !== null && error.code === "finance_refresh_required")
        return loadHistory(filter, start, null, false);
      unavailable();
      throw new Error(readMessage(error), { cause: error });
    }
    if (own !== io.session) return;
    safe(r.reference_sequence);
    if (start && (sequence === null || !r.transactions.length)) {
      const last = Math.max(0, Math.ceil(r.total / 25) - 1) * 25;
      if (last || (sequence !== null && r.total))
        return loadHistory(filter, Math.min(start, last), r.reference_sequence, false);
      start = 0;
    }
    if (stamp !== r.reference_sequence || accounts.sequence !== r.reference_sequence) {
      try { await prepareDirectory?.(r.reference_sequence); }
      catch (error) {
        if (own === io.session) unavailable();
        throw error;
      }
    }
    if (own !== io.session) return;
    activeFilter = filter;
    offset = start;
    $("history").dataset.offset = start;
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
    renderFilters();
    renderReading();
    let date = null, day = null;
    for (const [index, s] of r.transactions.entries()) {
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
      const returnFocus = () => transactionReturnFocus(s.id, index);
      const reuse = () => openTransaction(s.id, undefined, { reused: true, returnFocus });
      const edit = button("", () => {
        if (!editor.begin("detail", s, "账单详情 · 版本 " + s.version, returnFocus)) return;
        const fields = $("fields");
        for (const line of transactionLines(accounts, t)) fields.append(node("p", line, "transaction-detail"));
        fields.append(button(t.kind === "adjustment" ? "专用余额调整" : "编辑", () =>
          openTransaction(s.id, undefined, { returnFocus })));
        if (t.kind !== "adjustment") fields.append(button("再记一笔", reuse));
      });
      edit.dataset.editTransaction = s.id;
      edit.title = "查看账单详情";
      edit.append(main, amounts);
      card.append(edit);
      if (t.kind !== "adjustment") card.append(button("再记一笔", reuse));
      day.append(card);
    }
    if (!r.total) {
      const empty = $("transactions");
      if (filtered()) empty.append(node("p", "没有符合当前筛选的账单。"), button("清除筛选", () => apply(defaults)));
      else if (accounts.sequence !== null && !accounts.endpoints().length)
        empty.append(node("p", "先建立账户，再记录第一笔收支。"), button("新建账户", () => accounts.open()));
      else empty.append(node("p", "还没有账单。"), button("记一笔", () => openTransaction()));
    }
    io.lock();
  }
  function transactionFields(t, { fresh = false, reused = false, restoredKind } = {}) {
    const f = $("fields"),
      kind = field(f, "kind", "类型", "", "select");
    for (const [k, l] of Object.entries(labels)) if (k !== "adjustment") option(kind, k, l);
    kind.value = restoredKind ?? t?.kind ?? "expense";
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
    options.open = !!t?.note || (kind.value === "expense" && t?.included_in_budget === false);
    f.append(options);
    field(options, "minute", "分钟时间（与业务日期分开）", t?.minute || "12:00", "time").required = true;
    field(options, "note-value", "备注", t?.note || "", "textarea");
    const budget = field(options, "budget-flag", "计入预算", "", "checkbox");
    budget.checked = t?.included_in_budget ?? true;
    const guidance = node("p", fresh
      ? (reused ? "正在再记一笔：仅复用类型、可用账户币种、分类和预算设置。金额与备注已清空。" : "账户币种沿用本浏览器同类型的上次成功录入；请填写本次实际金额。") +
        (t.date ? "业务日期已设为 " + t.date + "，保存前请核对。" : "离线参考日期已过期，请明确填写业务日期；联网后核对。")
      : "核对金额、账户与业务日期后保存。",
      "entry-guidance");
    guidance.append(document.createTextNode(" Ctrl/Cmd + Enter 保存；Tab 移到下一项。"));
    f.append(guidance);
    const byKind = new Map(), accountNotice = node("p", "", "entry-guidance");
    let activeKind = kind.value;
    accountNotice.hidden = true;
    accountNotice.setAttribute("role", "status");
    f.append(accountNotice);
    function checkEndpoints() {
      let cleared = false;
      for (const side of ["from", "to"]) {
        const select = $(side + "-endpoint");
        if (select.value && !entryEndpointAvailable(accounts.endpoint(select.value), date.value, date.max)) {
          select.value = "";
          cleared = true;
        }
      }
      if (cleared) {
        accountNotice.textContent = "已清空当日不可用的账户币种。已输入金额保留，请核对日期并重新选择账户。";
        accountNotice.hidden = false;
      }
    }
    date.addEventListener("input", checkEndpoints);
    date.addEventListener("change", checkEndpoints);
    function roles() {
      budget.parentElement.hidden = kind.value !== "expense";
      options.firstChild.textContent = kind.value === "expense" ? "时间、备注与预算设置" : "时间与备注";
      $("from-box").hidden = kind.value === "income";
      $("to-box").hidden = kind.value === "expense";
      $("from-amount").required = kind.value !== "income";
      $("to-amount").required = kind.value !== "expense";
      $("from-endpoint").required = kind.value !== "income";
      $("to-endpoint").required = kind.value !== "expense";
    }
    function legValues() {
      const values = {};
      for (const side of ["from", "to"])
        values[side] = { endpoint: $(side + "-endpoint").value, amount: $(side + "-amount").value };
      return values;
    }
    function switchKind() {
      if (kind.value === activeKind) return;
      byKind.get(activeKind).values = legValues();
      activeKind = kind.value;
      const next = byKind.get(activeKind)?.values ?? entryDefaults({
        generation: io.session.generation, reference: io.reference, offline: io.session.offline,
        endpoint: accounts.endpoint, selectedDate: date.value, kind: activeKind,
      });
      for (const side of ["from", "to"]) {
        $(side + "-endpoint").value = next[side]?.endpoint ?? "";
        $(side + "-amount").value = next[side]?.amount ?? "";
      }
      roles();
      accountNotice.hidden = true;
      checkEndpoints();
      if (!byKind.has(activeKind)) byKind.set(activeKind, { initial: JSON.stringify(legValues()) });
      editor.current.otherChanges = [...byKind].some(([type, input]) =>
        type !== activeKind && JSON.stringify(input.values) !== input.initial);
      if (fresh) $(activeKind === "income" ? "to-amount" : "from-amount").focus();
    }
    roles();
    if (editor.current.mode === "transaction") {
      byKind.set(activeKind, { initial: JSON.stringify(legValues()) });
      kind.addEventListener("input", switchKind);
      kind.addEventListener("change", switchKind);
    }
  }
  async function openTransaction(id, restored, { reused = false, returnFocus, check } = {}) {
    if (!restored && !check) {
      const opened = await editor.read((guard) => openTransaction(id, null, { reused, returnFocus, check: guard }));
      if (opened?.mode === "transaction" && editor.current === opened)
        $($("kind").value === "income" ? "to-amount" : "from-amount").focus();
      return;
    }
    const own = io.session;
    const result = !restored && id ? await io.api("/finance/entries/" + id) : null,
      snapshot = restored ? restored.snapshot : result?.finance;
    check?.();
    if (snapshot?.deleted) throw new Error("原账单已删除。");
    if (!restored && !own.offline) {
      // A single entry includes the server date and watermark. New entries only need a lightweight probe.
      const latest = result || await io.api("/finance/accounts?limit=1&directory_only=true");
      check();
      if (!own.offline && latest.reference_sequence !== accounts.sequence) {
        await accounts.load(check, true);
        check();
      } else if (!own.offline) io.reference = latest.reference;
    }
    if (snapshot?.data.kind === "adjustment") {
      if (reused) throw new Error("余额调整须重新核对当前余额，不能复用为交易。");
      return openAdjust(snapshot, (snapshot.data.from || snapshot.data.to).endpoint, undefined, returnFocus, check);
    }
    const fresh = !restored && (!id || reused);
    const title = reused ? "再记一笔 · 请核对后保存" : id ? "编辑账单（整笔）" : "记一笔";
    if (!editor.begin("transaction", reused ? null : snapshot, title, returnFocus)) return;
    const values = fresh ? entryDefaults({ generation: own.generation, reference: io.reference,
      offline: own.offline, endpoint: accounts.endpoint, source: reused ? snapshot.data : null }) : snapshot?.data;
    transactionFields(values, { fresh, reused, restoredKind: restored?.form.values.kind });
    editor.ready();
    return editor.current;
  }
  async function readBalance(id, check) {
    const e = accounts.endpoint(id) || editor.current?.endpointContext[id];
    if (!e) throw new Error("请刷新账户清单。");
    const { finance, balances, reference } = await io.api("/finance/entries/" + e.account.id);
    check();
    if (reference) io.reference = reference;
    const currency = finance.data?.currencies.find((c) => c.id === id);
    if (!currency || !balances?.[id]) throw new Error(io.session.offline
      ? "此账户的精确余额未缓存，不能离线发起调整。已保存的调整草稿仍可恢复。"
      : "账户币种已移除或起始日期之前余额未知，不能调整。");
    return { endpoint: id, accountVersion: finance.version, expected: balances[id].exact,
      endpointContext: { [id]: { ...currency, account: finance } } };
  }
  async function openAdjust(snapshot, id, restored, returnFocus, check) {
    if (!restored && !check)
      return editor.read((guard) => openAdjust(snapshot, id, null, returnFocus, guard));
    const context = restored?.form.context;
    const balance = context ? {
      endpoint: id, accountVersion: context.accountVersion, expected: context.expected,
      endpointContext: context.endpointContext,
    } : await readBalance(id, check);
    if (!editor.begin("adjust", snapshot, "专用余额调整 · " + accounts.text(id), returnFocus)) return;
    const editing = editor.current;
    const selector = accounts.field($("fields"), "adjust-endpoint", "调整账户币种（更换后重新核对目标余额）", id);
    const baseline = node("p");
    $("fields").append(baseline);
    const target = moneyField($("fields"), "target", "目标余额（可负）");
    function applyBalance(next) {
      Object.assign(editing, next);
      const e = next.endpointContext[next.endpoint];
      const label = e.account.data.name + " / " + e.currency;
      editing.title = $("editor-title").textContent = "专用余额调整 · " + label;
      selector.value = next.endpoint;
      selector.selectedOptions[0].textContent = label;
      target.value = next.expected;
      baseline.textContent = "基准精确余额 " + next.expected +
        "；保存漏记补记差额，不进入收支或预算。账户设置和余额会在同一事务再次核对。";
    }
    applyBalance(balance);
    // Never capture the tentative selection with the old target and version.
    selector.addEventListener("input", (event) => event.stopPropagation());
    selector.addEventListener("change", (event) => {
      event.stopPropagation();
      const next = selector.value;
      selector.value = editing.endpoint;
      if (!next || next === editing.endpoint) return;
      editor.read(async (guard) => {
        const updated = await readBalance(next, guard);
        applyBalance(updated);
        editing.draftId = crypto.randomUUID();
        editor.changed();
      }).catch(show);
    });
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
    editor.ready();
  }
  function page(delta) {
    return io.readView(() => loadHistory(activeFilter, offset + delta, stamp));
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
        included_in_budget: kind === "expense" && $("budget-flag").checked,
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
    history = stamp = prepareDirectory = null;
    offset = 0;
    delete $("history").dataset.offset;
    setCategories([]);
    activeFilter = defaults;
    restoreFilters(defaults);
    renderFilters();
    $("filters").hidden = true;
    $("toggle-history-filters").setAttribute("aria-expanded", "false");
    $("history-reading-details").open = false;
    $("transactions").replaceChildren();
    $("daily").replaceChildren();
    $("page-info").textContent = "";
  }
  function first(readiness) {
    const resume = Number($("history").dataset.resume);
    delete $("history").dataset.resume;
    if (resume > 0 && resume <= 100000 && resume % 25 === 0 && !filtered()) offset = resume;
    prepareDirectory = readiness;
    return loadHistory(activeFilter, offset, offset && !io.session.syncIncomplete ? io.session.cursor : null);
  }
  function mount() {
    selectCodes($("currency"));
    defaults = buildFilterQuery();
    activeFilter = defaults;
    on("amount-mode", "change", updateAmountMode);
    on("new-transaction", "click", () => openTransaction(undefined, undefined, { returnFocus: transactionReturnFocus }));
    const filters = $("filters");
    on("reset-filters", "click", () => {
      restoreFilters(defaults);
      filters.requestSubmit();
    });
    on("toggle-history-filters", "click", (event) => {
      const expanded = filters.hidden;
      restoreFilters(activeFilter);
      filters.hidden = !expanded;
      event.currentTarget.setAttribute("aria-expanded", String(expanded));
    });
    on("history-reading-details", "toggle", renderReading);
    on("filters", "submit", async (e) => {
      e.preventDefault();
      if (!io.session || io.busy || io.pending) return;
      await apply(buildFilterQuery());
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
    unavailable,
    lock,
    reset,
    mount,
    remember: (data) => rememberEntryPreference(io.session?.generation, data, accounts.endpoint),
  };
}
