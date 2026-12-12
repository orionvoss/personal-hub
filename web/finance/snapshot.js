// Both online pages retain full typed finance aggregates in baseline state.
import { validVersionReceipt } from "/assets/shared/requests.js";

export function validateFinance(s) {
  const fail = () => {
    throw new Error("财务同步快照不兼容，请重新加载最新页面。");
  };
  if (
    !s ||
    !["account", "transaction", "budget", "bill_plan", "bill_period"].includes(s.kind) ||
    typeof s.deleted !== "boolean" ||
    s.deleted !== (s.data === null) ||
    (s.data && s.data.type !== s.kind)
  )
    fail();
  const terms = (t) => {
    if (
      !t ||
      !["income", "expense"].includes(t.kind) ||
      !Number.isInteger(t.day) ||
      t.day < 1 ||
      t.day > 31 ||
      typeof t.name !== "string" ||
      typeof t.endpoint !== "string" ||
      typeof t.currency !== "string" ||
      typeof t.included_in_budget !== "boolean"
    )
      fail();
  };
  if (s.data && s.kind === "bill_plan") {
    if (
      typeof s.data.start_month !== "string" ||
      !Array.isArray(s.data.revisions) ||
      !s.data.revisions.length ||
      s.data.revisions.length > 256 ||
      s.data.revisions[0].from_month !== s.data.start_month
    )
      fail();
    let prior = "";
    for (const r of s.data.revisions) {
      terms(r.terms);
      if (typeof r.from_month !== "string" || r.from_month <= prior) fail();
      prior = r.from_month;
    }
  }
  if (s.kind === "bill_period") {
    if (
      s.deleted ||
      s.version !== 1 ||
      typeof s.data.plan_id !== "string" ||
      typeof s.data.month !== "string" ||
      typeof s.data.due_date !== "string" ||
      !["skipped", "confirmed"].includes(s.data.handling?.status)
    )
      fail();
    terms(s.data.terms);
    if (
      s.data.handling.status === "confirmed" &&
      (typeof s.data.handling.transaction_id !== "string" || !s.data.handling.actual)
    )
      fail();
  }
  function check(v) {
    if (Array.isArray(v)) v.forEach(check);
    else if (v && typeof v === "object")
      for (const [k, x] of Object.entries(v)) {
        if (["initial", "amount", "limit"].includes(k)) {
          if (typeof x !== "string" || !/^-?\d+(\.\d{1,8})?$/.test(x)) fail();
          const neg = x.startsWith("-"),
            parts = (neg ? x.slice(1) : x).split(".");
          const n =
            (BigInt(parts[0]) * 100000000n + BigInt((parts[1] || "").padEnd(8, "0"))) *
            (neg ? -1n : 1n);
          if (n < -9223372036854775808n || n > 9223372036854775807n) fail();
        } else check(x);
      }
  }
  check(s.data);
}

export function validateFinanceLinks(state) {
  const endpoints = new Set();
  for (const [key, snapshot] of state)
    if (key.startsWith("finance:") && snapshot.kind === "account" && !snapshot.deleted)
      for (const c of snapshot.data.currencies) endpoints.add(c.id);
  for (const [key, snapshot] of state) {
    if (!key.startsWith("finance:")) continue;
    if (snapshot.kind === "transaction" && !snapshot.deleted)
      for (const leg of [snapshot.data.from, snapshot.data.to])
        if (leg && !endpoints.has(leg.endpoint)) throw new Error("恢复基线的账户关联尚不完整。");
    if (snapshot.kind !== "bill_period" || snapshot.deleted) continue;
    const data = snapshot.data;
    if (state.get("finance:" + data.plan_id)?.kind !== "bill_plan") throw new Error("恢复基线的计划关联尚不完整。");
    if (data.handling.status === "confirmed" && state.get("finance:" + data.handling.transaction_id)?.kind !== "transaction")
      throw new Error("恢复基线的交易关联尚不完整。");
  }
}

// History needs account names and categories, not calculated balances.
export function historyDirectory(own, sequence) {
  if (own.syncIncomplete || sequence !== own.cursor) return null;
  const accounts = [], categories = new Set();
  for (const [key, entry] of own.state) {
    if (!key.startsWith("finance:") || entry.deleted) continue;
    if (entry.kind === "account") accounts.push(entry);
    if (entry.kind === "transaction") categories.add(entry.data.category);
    // Let the normal queries report their limits rather than silently truncating.
    if (accounts.length > 10000 || categories.size > 1000) return null;
  }
  accounts.sort((a, b) => a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  return { accounts, categories: [...categories].sort() };
}

export const financeSync = {
  entities: { finance: (snapshot) => validateFinance(snapshot) },
  linkValidators: [validateFinanceLinks],
};

export const financeOffline = {
  isCacheable(url, method = "GET") {
    return method === "GET" && /^\/finance\/(?:accounts|transactions|categories|month|bill-periods|entries\/[\w-]+|bills(?:\/[\w-]+\/periods\/\d{4}-\d{2})?)$/.test(url.pathname);
  },
  readSnapshot(own, url, deletedSnapshot) {
    const match = /^\/finance\/entries\/([\w-]+)$/.exec(url.pathname);
    if (!match) return null;
    const snapshot = own.state.get("finance:" + match[1]);
    return snapshot?.deleted ? deletedSnapshot : snapshot ? { finance: structuredClone(snapshot) } : null;
  },
};

export function validFinanceReceipt(item, data) {
  const body = item.body;
  if (data.unchanged === true) {
    return ["adjust", "end_bill"].includes(body.operation.type)
      && data.finance === null && data.sequence === null
      && Number.isSafeInteger(data.reference_sequence);
  }
  return validVersionReceipt(data, "finance", body.id ?? item.path.split("/")[2], body.base_version);
}

export const financeReferences = [
  {
    kind: "finance",
    label: "记账",
    href: (id) => "/finance?" + new URLSearchParams({ open: "entry", id }),
    cachedTitle(snapshot) {
      const data = snapshot.data || snapshot;
      return data.name || data.terms?.name || data.revisions?.at(-1)?.terms?.name || { budget: "月预算", bill_period: "账期" }[snapshot.kind];
    },
  },
];
