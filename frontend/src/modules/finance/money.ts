import type { BudgetHealthState, BudgetMetrics } from "./types";

// Strict 8-decimal fixed-point math using BigInt only.
// Floating-point arithmetic (Number/parseFloat) is strictly forbidden for monetary values.
export const MONEY_SCALE = 100_000_000n;
export const I64_MIN = -9223372036854775808n;
export const I64_MAX = 9223372036854775807n;

export type MoneyParseError =
  | "invalid_money"
  | "money_precision"
  | "money_overflow";

export type MoneyParseResult =
  | { ok: true; scaled: bigint; canonical: string }
  | { ok: false; code: MoneyParseError };

function parseUnsignedDecimalToScaled(input: string): MoneyParseResult {
  if (!input || input.length > 128) {
    return { ok: false, code: "invalid_money" };
  }
  let negative = false;
  let rest = input;
  const first = input[0];
  if (first === "-") {
    negative = true;
    rest = input.slice(1);
  } else if (first === "+") {
    rest = input.slice(1);
  }
  const parts = rest.split(".");
  if (parts.length > 2) return { ok: false, code: "invalid_money" };
  const whole = parts[0] ?? "";
  const rawFraction = parts[1];
  if (!whole || !/^\d+$/.test(whole)) {
    return { ok: false, code: "invalid_money" };
  }
  if (rawFraction !== undefined && (!rawFraction || !/^\d+$/.test(rawFraction))) {
    return { ok: false, code: "invalid_money" };
  }
  const trimmedFraction = (rawFraction ?? "").replace(/0+$/, "");
  if (trimmedFraction.length > 8) {
    return { ok: false, code: "money_precision" };
  }
  const wholeScaled = BigInt(whole) * MONEY_SCALE;
  const fractionScaled = trimmedFraction
    ? BigInt(trimmedFraction.padEnd(8, "0"))
    : 0n;
  const magnitude = wholeScaled + fractionScaled;
  const signed = negative && magnitude !== 0n ? -magnitude : magnitude;
  return { ok: true, scaled: signed, canonical: formatCanonicalMoney(signed) };
}

export function parseExactMoney(input: string): MoneyParseResult {
  const parsed = parseUnsignedDecimalToScaled(input);
  if (!parsed.ok) return parsed;
  if (parsed.scaled < I64_MIN || parsed.scaled > I64_MAX) {
    return { ok: false, code: "money_overflow" };
  }
  return parsed;
}

// Parse unbounded exact decimal strings returned by server i128 totals.
export function parseExactI128(input: string): bigint | null {
  if (!input || input.length > 160) return null;
  let negative = false;
  let rest = input;
  if (rest[0] === "-") {
    negative = true;
    rest = rest.slice(1);
  } else if (rest[0] === "+") {
    rest = rest.slice(1);
  }
  const parts = rest.split(".");
  if (parts.length > 2) return null;
  const whole = parts[0] ?? "";
  const rawFraction = parts[1];
  if (!whole || !/^\d+$/.test(whole)) return null;
  if (rawFraction !== undefined && (!rawFraction || !/^\d+$/.test(rawFraction))) {
    return null;
  }
  const trimmed = (rawFraction ?? "").replace(/0+$/, "");
  if (trimmed.length > 8) return null;
  const magnitude =
    BigInt(whole) * MONEY_SCALE + (trimmed ? BigInt(trimmed.padEnd(8, "0")) : 0n);
  return negative && magnitude !== 0n ? -magnitude : magnitude;
}

export function formatCanonicalMoney(scaled: bigint): string {
  const negative = scaled < 0n;
  const abs = negative ? -scaled : scaled;
  const whole = abs / MONEY_SCALE;
  const frac = (abs % MONEY_SCALE).toString().padStart(8, "0").replace(/0+$/, "");
  return `${negative ? "-" : ""}${whole}${frac ? `.${frac}` : ""}`;
}

export function formatExactAmount(exact: string): string {
  const negative = exact.startsWith("-");
  const body = negative ? exact.slice(1) : exact;
  const [whole = "0", fraction = ""] = body.split(".");
  const normalizedFrac = fraction.padEnd(2, "0");
  return `${negative ? "-" : ""}${whole}.${normalizedFrac}`;
}

export function stripLeadingSign(exact: string): string {
  return exact.startsWith("-") ? exact.slice(1) : exact;
}

export function compareExactMoney(a: string, b: string): -1 | 0 | 1 | null {
  const left = parseExactMoney(a);
  const right = parseExactMoney(b);
  if (!left.ok || !right.ok) return null;
  return left.scaled < right.scaled ? -1 : left.scaled > right.scaled ? 1 : 0;
}

// Computes budget state, percentage string, and integer permille [0..1000] purely via BigInt.
export function computeBudgetMetrics(
  usedExact: string,
  limitExact: string,
  remainingExact: string,
): BudgetMetrics {
  const used = parseExactI128(usedExact) ?? 0n;
  const limit = parseExactI128(limitExact) ?? 0n;
  const remaining = parseExactI128(remainingExact) ?? 0n;
  const over = remaining < 0n;
  const exhausted = !over && remaining === 0n;
  const near = !over && !exhausted && limit > 0n && used * 5n >= limit * 4n;

  let state: BudgetHealthState = "normal";
  let stateLabel = "正常";
  if (over) {
    state = "over";
    stateLabel = "已超支";
  } else if (exhausted) {
    state = "exhausted";
    stateLabel = "已用尽";
  } else if (near) {
    state = "near";
    stateLabel = "接近阈值";
  }

  let percentLabel = "0.0%";
  let progressPermille = 0;
  if (limit > 0n) {
    const safeUsed = used > 0n ? used : 0n;
    // Tenths of a percent rounded HALF_UP: (safeUsed * 1000 + limit / 2) / limit
    const tenths = (safeUsed * 1000n + limit / 2n) / limit;
    const rawText = `${tenths / 10n}.${tenths % 10n}`;
    if (over && tenths <= 1000n) {
      percentLabel = ">100%";
    } else if (!over && remaining > 0n && tenths >= 1000n) {
      percentLabel = "<100%";
    } else {
      percentLabel = `${rawText}%`;
    }
    const clampedTenths = tenths > 1000n ? 1000n : tenths < 0n ? 0n : tenths;
    progressPermille = Number(clampedTenths);
  }

  return {
    state,
    stateLabel,
    percentLabel,
    progressPermille,
    over,
    diffExact: formatExactAmount(stripLeadingSign(remainingExact)),
  };
}

export function isValidIsoDate(value: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
  if (value < "0001-01-01" || value > "9999-12-31") return false;
  const parts = value.split("-");
  const year = Number(parts[0]);
  const month = Number(parts[1]);
  const day = Number(parts[2]);
  if (month < 1 || month > 12 || day < 1 || day > 31) return false;
  const dt = new Date(Date.UTC(year, month - 1, day));
  dt.setUTCFullYear(year);
  return (
    dt.getUTCFullYear() === year &&
    dt.getUTCMonth() === month - 1 &&
    dt.getUTCDate() === day
  );
}

export function isValidIsoMonth(value: string): boolean {
  if (!/^\d{4}-\d{2}$/.test(value)) return false;
  const parts = value.split("-");
  const year = Number(parts[0]);
  const month = Number(parts[1]);
  return year >= 1 && year <= 9999 && month >= 1 && month <= 12;
}

export function shiftIsoMonth(month: string, delta: number): string {
  if (!isValidIsoMonth(month)) return month;
  const parts = month.split("-");
  const year = Number(parts[0]);
  const mon = Number(parts[1]);
  const total = (year - 1) * 12 + (mon - 1) + delta;
  const clamped = Math.max(0, Math.min(9999 * 12 - 1, total));
  const nextYear = Math.floor(clamped / 12) + 1;
  const nextMonth = (clamped % 12) + 1;
  return `${String(nextYear).padStart(4, "0")}-${String(nextMonth).padStart(2, "0")}`;
}

export function isValidMinute(value: string): boolean {
  if (!/^\d{2}:\d{2}$/.test(value)) return false;
  const parts = value.split(":");
  const hour = Number(parts[0]);
  const min = Number(parts[1]);
  return hour >= 0 && hour < 24 && min >= 0 && min < 60;
}

export function utf8Bytes(text: string): number {
  return new TextEncoder().encode(text).length;
}
