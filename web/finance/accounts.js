import { $, node } from "/assets/shared/dom.js";
import { failure, safe, on } from "./ui.js";
import { field, moneyField, option, selectCodes, button } from "./forms.js";
import { formatAmount } from "./presentation.js";

export function createAccounts({ io, editor, openAdjust }) {
  let accounts = [], balances = {}, directorySequence = null;
  const endpoints = () =>
    accounts.flatMap((a) => a.data.currencies.map((c) => ({ ...c, account: a })));
  const endpoint = (id) => endpoints().find((e) => e.id === id);
  function endpointText(id) {
    const e = endpoint(id);
    return e ? e.account.data.name + " / " + e.currency : id;
  }
  async function loadAccounts(check, directoryOnly = false) {
    const own = io.session, nextAccounts = [], nextBalances = {};
    let after = "", sequence = null, reference, more;
    do {
      const r = await io.api("/finance/accounts?limit=100&after=" + encodeURIComponent(after) + (directoryOnly ? "&directory_only=true" : ""), "GET", undefined, own);
      if (own !== io.session) return;
      check?.();
      safe(r.reference_sequence);
      if (sequence !== null && sequence !== r.reference_sequence)
        throw failure("finance_refresh_required");
      sequence = r.reference_sequence;
      reference = r.reference;
      nextAccounts.push(...r.accounts);
      Object.assign(nextBalances, r.balances);
      for (const a of r.accounts) safe(a.version);
      after = r.next_after;
      more = r.has_more;
      if (nextAccounts.length > 10000) throw new Error("账户超过页面一万项上限。");
    } while (more);
    setDirectory(nextAccounts, sequence);
    io.reference = reference;
    if (directoryOnly) return;
    balances = nextBalances;
    $("more-accounts").hidden = true;
    renderAccounts();
    $("account-cache").textContent = io.cacheLabel("余额与账户");
  }
  function setDirectory(entries, sequence = null) {
    directorySequence = sequence;
    accounts = entries;
    const filter = $("account-filter"),
      old = filter.value;
    filter.replaceChildren();
    option(filter, "", "全部账户");
    for (const a of accounts) option(filter, a.id, a.data.name);
    if ([...filter.options].some((o) => o.value === old)) filter.value = old;
  }
  function renderAccounts() {
    $("account-list").replaceChildren();
    for (const a of accounts) {
      const card = node("div");
      card.className = "card";
      const heading = node("div", undefined, "account-heading");
      heading.append(
        node("strong", a.data.name),
        button("编辑账户", () => editor.read((check) => openAccount(a.id, undefined, check))),
      );
      card.append(heading);
      for (const c of a.data.currencies) {
        const row = node("div", undefined, "account-balance"), value = node("div");
        value.append(node("small", c.currency),
          node("div", balances[c.id] ? formatAmount(balances[c.id].exact) : "余额未知", "balance-amount"),
          node("small", "起始 " + c.start_date));
        row.append(value, button("余额调整", () => openAdjust(null, c.id)));
        card.append(row);
      }
      $("account-list").append(card);
    }
    if (!accounts.length) $("account-list").append(node("p", "还没有账户。先新建账户与币种，再记录收支。", "empty"));
  }
  function currencyRow(c, locked = !!c) {
    const row = node("div");
    row.className = "currency-row";
    row.dataset.endpoint = c?.id || crypto.randomUUID();
    const s = field(row, "code-" + row.dataset.endpoint, "币种", "", "select");
    selectCodes(s, c?.currency);
    if (locked) {
      s.dataset.immutable = "true";
      s.disabled = true;
    }
    moneyField(
      row,
      "initial-" + row.dataset.endpoint,
      "起始金额（可负；最多八位有效小数）",
      c?.initial ?? "0",
    );
    const start = field(
      row,
      "start-" + row.dataset.endpoint,
      "起始日期",
      c?.start_date ?? io.reference.today,
      "date",
    );
    start.required = true;
    const remove = node("button", "移除此币种配置");
    remove.type = "button";
    remove.dataset.editControl = "";
    remove.addEventListener("click", () => {
      if (!io.busy && !io.pending) { row.remove(); editor.changed(); }
    });
    row.append(remove);
    $("currencies").append(row);
  }
  async function openAccount(id, restored, check) {
    const snapshot = restored ? restored.snapshot : id ? (await io.api("/finance/entries/" + id)).finance : null;
    check?.();
    if (snapshot?.deleted) throw failure("finance_deleted");
    if (!editor.begin("account", snapshot, id ? "编辑账户" : "新建账户")) return;
    field($("fields"), "account-name", "账户名称", snapshot?.data.name ?? "").required = true;
    $("fields").append(
      node(
        "p",
        "初始金额是起始日期当天所有交易之前的余额；此前余额未知。已有币种身份固定，改币种请添加新配置。",
      ),
    );
    const rows = node("div");
    rows.id = "currencies";
    $("fields").append(rows);
    for (const c of snapshot?.data.currencies || [null]) currencyRow(c);
    const add = node("button", "添加币种");
    add.type = "button";
    add.dataset.editControl = "";
    add.addEventListener("click", () => {
      if (!io.busy && !io.pending && rows.children.length < 8) { currencyRow(null); editor.changed(); }
    });
    $("fields").append(add);
    io.lock();
    editor.ready();
    if (restored) {
      $("account-name").value = restored.form.values.name;
      rows.replaceChildren();
      for (const c of restored.form.values.currencies) currencyRow(c, c.locked);
      io.lock();
    }
  }
  function endpointField(parent, id, label, value) {
    const s = field(parent, id, label, "", "select");
    option(s, "", "请选择账户币种");
    for (const e of endpoints()) option(s, e.id, e.account.data.name + " / " + e.currency);
    if (value && ![...s.options].some((o) => o.value === value)) option(s, value, "原账户币种 · " + value);
    s.value = value || "";
    return s;
  }
  function operation() {
    const currencies = [...$("fields").querySelectorAll(".currency-row")].map((row) => {
      const id = row.dataset.endpoint;
      return {
        id,
        currency: $("code-" + id).value,
        initial: $("initial-" + id).value,
        start_date: $("start-" + id).value,
      };
    });
    return { type: "put", data: { type: "account", name: $("account-name").value, currencies } };
  }
  function reset() {
    setDirectory([]);
    balances = {};
    $("account-list").replaceChildren();
    $("account-cache").textContent = "";
  }
  function lock() {
    $("more-accounts").disabled = io.busy || !!io.pending || !io.session;
  }
  function mount() {
    on("new-account", "click", () => openAccount());
    on("more-accounts", "click", io.refresh);
  }
  return {
    load: loadAccounts,
    get sequence() { return directorySequence; },
    name: (id) => accounts.find((a) => a.id === id)?.data.name,
    setDirectory,
    open: openAccount,
    endpoint,
    endpoints,
    text: endpointText,
    field: endpointField,
    operation,
    restore: (record) => openAccount(record.snapshot?.id, record),
    lock,
    reset,
    mount,
  };
}
