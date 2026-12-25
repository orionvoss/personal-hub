import {
  readDisplayZone,
  readPreference,
  writePreference,
} from "@/core/preferences";
import { isValidIsoDate } from "./money";
import type {
  FinanceCurrencyCode,
  FinanceEndpointInfo,
  FinanceReference,
  FinanceTabKey,
  FinanceTransactionData,
  FinanceTransactionKind,
  FinanceTransactionPayload,
} from "./types";

const ENTRY_KINDS: ("expense" | "income" | "transfer")[] = [
  "expense",
  "income",
  "transfer",
];
const TAB_KEY = "finance-tab";
const entryPrefKey = (generation: string) => `finance-entry:${generation}`;

type StoredLegPreference = {
  endpoint: string;
  currency: FinanceCurrencyCode;
};
type StoredKindPreference = Partial<
  Record<"from" | "to", StoredLegPreference>
>;

export function businessClock(value = new Date()): {
  date: string;
  minute: string;
} {
  const parts = new Intl.DateTimeFormat("en-CA", {
    timeZone: readDisplayZone(),
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).formatToParts(value);
  const part = (type: Intl.DateTimeFormatPartTypes) =>
    parts.find((item) => item.type === type)?.value ?? "00";
  return {
    date: `${part("year")}-${part("month")}-${part("day")}`,
    minute: `${part("hour")}:${part("minute")}`,
  };
}

export function entryEndpointAvailable(
  endpoint: FinanceEndpointInfo | undefined | null,
  date: string,
  today: string,
): boolean {
  if (!endpoint || !isValidIsoDate(date) || !isValidIsoDate(today)) return false;
  return date <= today && endpoint.start_date <= date;
}

export interface EntryDraftDefaults {
  kind: "expense" | "income" | "transfer";
  date: string;
  minute: string;
  from: { endpoint: string; amount: string } | null;
  to: { endpoint: string; amount: string } | null;
  category: string;
  note: string;
  included_in_budget: boolean;
}

export function entryDefaults({
  generation,
  reference,
  offline,
  endpoint,
  source,
  selectedDate,
  kind,
}: {
  generation: string;
  reference: FinanceReference;
  offline: boolean;
  endpoint: (id: string) => FinanceEndpointInfo | undefined;
  source?: FinanceTransactionPayload | FinanceTransactionData | null;
  selectedDate?: string;
  kind?: FinanceTransactionKind;
}): EntryDraftDefaults {
  const clock = businessClock();
  const targetKind: "expense" | "income" | "transfer" =
    kind && ENTRY_KINDS.includes(kind as "expense" | "income" | "transfer")
      ? (kind as "expense" | "income" | "transfer")
      : source && ENTRY_KINDS.includes(source.kind as "expense" | "income" | "transfer")
        ? (source.kind as "expense" | "income" | "transfer")
        : "expense";
  const date =
    selectedDate === undefined
      ? offline && reference.today !== clock.date
        ? ""
        : reference.today
      : selectedDate;

  const stored = readPreference<Record<string, StoredKindPreference>>(
    entryPrefKey(generation),
    {},
  );
  const preference =
    stored && typeof stored === "object" ? stored[targetKind] : undefined;

  const buildLeg = (
    side: "from" | "to",
  ): { endpoint: string; amount: string } | null => {
    if (
      (targetKind === "income" && side === "from") ||
      (targetKind === "expense" && side === "to")
    ) {
      return null;
    }
    const saved = source ? source[side] : preference?.[side];
    const current =
      saved && typeof saved.endpoint === "string"
        ? endpoint(saved.endpoint)
        : undefined;
    const savedCurrency =
      saved && "currency" in saved ? saved.currency : undefined;
    const valid =
      entryEndpointAvailable(current, date, reference.today) &&
      (Boolean(source) || current?.currency === savedCurrency);
    // Amounts are ALWAYS cleared for new and reused transactions.
    return { endpoint: valid && current ? current.id : "", amount: "" };
  };

  return {
    kind: targetKind,
    date,
    minute: clock.minute,
    from: buildLeg("from"),
    to: buildLeg("to"),
    category: source?.category ?? "其他",
    note: "",
    included_in_budget: source?.included_in_budget ?? true,
  };
}

// Called ONLY after a confirmed write receipt for a non-deleted transaction put.
// Never persists amounts, dates, categories, or notes.
export function rememberEntryPreference(
  generation: string | undefined,
  data: FinanceTransactionData | undefined | null,
  endpoint: (id: string) => FinanceEndpointInfo | undefined,
): void {
  if (!generation || data?.type !== "transaction") return;
  if (!ENTRY_KINDS.includes(data.kind as "expense" | "income" | "transfer")) {
    return;
  }
  const stored = readPreference<Record<string, StoredKindPreference>>(
    entryPrefKey(generation),
    {},
  );
  const next: Record<string, StoredKindPreference> = {};
  for (const kind of ENTRY_KINDS) {
    const prev = stored && typeof stored === "object" ? stored[kind] : undefined;
    if (prev && typeof prev === "object") next[kind] = prev;
  }
  const entry: StoredKindPreference = {};
  for (const side of ["from", "to"] as const) {
    const leg = data[side];
    if (!leg) continue;
    const current = endpoint(leg.endpoint);
    if (current) {
      entry[side] = { endpoint: current.id, currency: current.currency };
    }
  }
  next[data.kind] = entry;
  writePreference(entryPrefKey(generation), next);
}

const VALID_TABS = new Set<FinanceTabKey>([
  "history",
  "accounts",
  "bills",
  "month",
]);

export function readRememberedFinanceTab(): FinanceTabKey {
  const saved = readPreference<unknown>(TAB_KEY, "history");
  return typeof saved === "string" && VALID_TABS.has(saved as FinanceTabKey)
    ? (saved as FinanceTabKey)
    : "history";
}

export function writeRememberedFinanceTab(tab: FinanceTabKey): void {
  writePreference(TAB_KEY, tab);
}
