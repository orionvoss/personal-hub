export const codes = ["CNY", "GBP", "USD", "EUR", "JPY", "HKD", "SGD", "AUD"];
export const labels = { income: "收入", expense: "支出", transfer: "转账", adjustment: "余额调整" };
export function formatAmount(exact) {
  const [whole, fraction = ""] = exact.split(".");
  return whole + "." + fraction.padEnd(2, "0");
}
