import { ChevronRight } from "lucide-react";
import { useState, type ReactNode } from "react";
import { cn } from "@/lib/utils";
import type { MailAccountSnapshot, MailProvider } from "./types";
import { MAIL_PROVIDER_NAMES } from "./validation";
import { groupAccounts } from "./navigation";

export function MailCount({ count = 0, trash = false }: { count?: number; trash?: boolean }) {
  if (!count) return null;
  return (
    <span
      className={cn(
        "ml-auto inline-flex h-5 min-w-6 shrink-0 items-center justify-center rounded-md px-1.5 text-[11px] font-semibold tabular-nums",
        trash ? "bg-line-subtle text-ink-secondary" : "bg-accent/20 text-[#c6ceff]",
      )}
    >
      {count}<span className="sr-only">{trash ? " 封邮件" : " 封未读"}</span>
    </span>
  );
}

export function MailAccountGroups({
  accounts,
  selectedAccount,
  unread,
  query = "",
  children,
}: {
  accounts: MailAccountSnapshot[];
  selectedAccount?: string;
  unread?: Map<string, number>;
  query?: string;
  children: (account: MailAccountSnapshot) => ReactNode;
}) {
  const picker = selectedAccount !== undefined;
  const [expanded, setExpanded] = useState<Partial<Record<MailProvider, boolean>>>({});
  const needle = query.trim().toLowerCase();
  const groups = groupAccounts(accounts).map(([provider, accounts]) => ({
    provider,
    count: accounts.reduce((sum, { id }) => sum + (unread?.get(id) ?? 0), 0),
    group: accounts.filter(({ data }) => !needle || data!.label.toLowerCase().includes(needle) ||
      data!.address?.toLowerCase().includes(needle)),
  }));
  if (needle && !groups.some(({ group }) => group.length)) {
    return <p className="py-4 text-center text-xs text-ink-muted">没有匹配的邮箱</p>;
  }

  return groups.map(({ provider, count, group }) => {
    if (!group.length) return null;
    const selected = group.some((account) => account.id === selectedAccount);
    const open = !!needle || (expanded[provider] ?? selected);
    return (
      <details
        key={provider + needle}
        open={open}
        onToggle={(event) => {
          // Search results open independently of the user's normal disclosure state.
          const next = event.currentTarget.open;
          if (!needle && next !== open) {
            setExpanded((prev) => ({ ...prev, [provider]: next }));
          }
        }}
        className={cn("group", !picker && "border-t border-line-subtle py-1")}
      >
        <summary
          className={cn(
            "flex cursor-pointer list-none items-center gap-2 rounded-lg px-2 py-2.5 font-semibold hover:bg-surface-hover focus-visible:-outline-offset-2",
            picker ? "px-2.5 text-[13px]" : "text-sm",
            selected ? "text-[#d4daff]" : picker && !count ? "font-medium text-ink-secondary" : "text-ink",
          )}
        >
          <ChevronRight className="size-4 text-ink-secondary group-open:rotate-90" />
          {MAIL_PROVIDER_NAMES[provider]}
          {picker ? <MailCount count={count} /> : <span className="rounded-md bg-line-subtle px-1.5 text-xs font-medium text-ink-secondary tabular-nums">
            {group.length}
          </span>}
        </summary>
        <div className={picker ? "pl-3" : "grid grid-cols-1 gap-2.5 pt-1 pb-2 md:grid-cols-2"}>
          {group.map(children)}
        </div>
      </details>
    );
  });
}
