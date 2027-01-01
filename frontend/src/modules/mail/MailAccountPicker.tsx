import { Check, ChevronDown, Search } from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { cn } from "@/lib/utils";
import { MailAccountGroups, MailCount } from "./MailAccountGroups";
import type { MailAccountSnapshot } from "./types";

export function MailAccountPicker({
  accounts,
  selectedAccount,
  unread,
  disabled,
  onSelectAccount,
}: {
  accounts: MailAccountSnapshot[];
  selectedAccount: string;
  unread: Map<string, number>;
  disabled: boolean;
  onSelectAccount: (accountId: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const panel = useRef<HTMLDivElement>(null);
  const selected = accounts.find((account) => account.id === selectedAccount)?.data;

  const selectedUnread = unread.get(selectedAccount);

  useEffect(() => {
    if (!open) return;
    if (disabled) {
      panel.current?.hidePopover();
      return;
    }
    if (!window.matchMedia("(pointer: coarse)").matches) {
      panel.current?.querySelector("input")?.focus({ preventScroll: true });
    }
    panel.current?.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
  }, [disabled, open]);

  function navigate(event: KeyboardEvent<HTMLDivElement>) {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Enter" && event.target instanceof HTMLInputElement) {
      const target = query.trim() ? "details[open] button" : "[aria-current]";
      event.currentTarget.querySelector<HTMLButtonElement>(target)?.click();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const items = [...event.currentTarget.querySelectorAll<HTMLElement>(
      "input, summary, details[open] button, button[data-account='']",
    )];
    const index = items.indexOf(event.target as HTMLElement);
    const step = event.key === "ArrowDown" ? 1 : -1;
    items[(index + step + items.length) % items.length]?.focus();
  }

  function option(id: string, label: string, address?: string | null) {
    const current = id === selectedAccount;
    return (
      <button
        key={id}
        type="button"
        data-account={id}
        title={address ? `${label} · ${address}` : label}
        aria-current={current ? "true" : undefined}
        onClick={() => {
          panel.current?.hidePopover();
          onSelectAccount(id);
        }}
        className={cn(
          "flex w-full cursor-pointer items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-left text-[13px] focus-visible:-outline-offset-2",
          current ? "bg-accent-soft text-[#d4daff]" : "text-ink-secondary hover:bg-surface-hover hover:text-ink",
          unread.get(id) && "font-semibold text-ink",
        )}
      >
        <span className="min-w-0 flex-1">
          <span className="block truncate">{label}</span>
          {address && <span className="block wrap-anywhere text-xs font-normal text-ink-secondary">{address}</span>}
        </span>
        {current && <Check className="size-4 shrink-0 text-accent" />}
        <MailCount count={unread.get(id)} />
      </button>
    );
  }

  return (
    <>
      <button
        id="mail-filter-account"
        type="button"
        disabled={disabled}
        popoverTarget="mail-account-picker"
        aria-expanded={open}
        title={selected?.address ?? undefined}
        aria-label={`来源邮箱，${selected?.label ?? "全部邮箱"}${selectedUnread ? `，${selectedUnread} 封未读` : ""}`}
        className="flex h-9 w-full cursor-pointer items-center justify-between gap-2 rounded-lg border border-line bg-input px-3 text-[13px] text-ink hover:border-line-strong disabled:opacity-45"
      >
        <span className={cn("truncate", selectedUnread && "font-semibold")}>{selected?.label ?? "全部邮箱"}</span>
        <MailCount count={selectedUnread} />
        <ChevronDown className={cn("size-4 shrink-0 text-ink-muted", open && "rotate-180")} />
      </button>
      <div
        id="mail-account-picker"
        ref={panel}
        popover="auto"
        onToggle={(event) => {
          if (event.target !== event.currentTarget) return;
          setOpen(event.newState === "open");
          setQuery("");
        }}
        onKeyDown={navigate}
        className="hub-mail-picker m-auto w-[min(20rem,calc(100vw-4rem))] overflow-hidden rounded-xl border border-line-strong bg-elevated text-ink shadow-xl"
      >
        {open && <>
          <div className="relative flex items-center border-b border-line-subtle p-2">
            <Search className="pointer-events-none absolute left-4 size-3.5 text-ink-muted" />
            <input
              type="search"
              aria-label="筛选邮箱"
              placeholder="筛选邮箱…"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              className="h-9 w-full rounded-md border border-line bg-input pr-2.5 pl-8 text-[13px] placeholder:text-ink-muted"
            />
          </div>
          <div className="p-1">
            {!query.trim() && option("", "全部邮箱")}
            <div className="max-h-[min(22rem,45dvh)] overflow-y-auto">
              <MailAccountGroups accounts={accounts} unread={unread} selectedAccount={selectedAccount} query={query}>
                {({ id, data }) => data && option(id, data.label, data.address)}
              </MailAccountGroups>
            </div>
          </div>
        </>}
      </div>
    </>
  );
}
