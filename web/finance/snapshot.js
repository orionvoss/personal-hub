// Both online pages retain full typed finance aggregates in baseline state.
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
