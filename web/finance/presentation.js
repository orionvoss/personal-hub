export const codes = ["CNY", "GBP", "USD", "EUR", "JPY", "HKD", "SGD", "AUD"];
export const labels = { income: "收入", expense: "支出", transfer: "转账", adjustment: "余额调整" };
export function rounded(s) {
  let negative = s.startsWith("-");
  if (negative) s = s.slice(1);
  let [w, f = ""] = s.split(".");
  let n = BigInt(w) * 100000000n + BigInt(f.padEnd(8, "0"));
  let c = (n + 500000n) / 1000000n;
  return (
    (negative && c > 0n ? "-" : "") +
    (c / 100n).toString() +
    "." +
    (c % 100n).toString().padStart(2, "0")
  );
}
