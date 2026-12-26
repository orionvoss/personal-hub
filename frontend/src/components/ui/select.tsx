import { Check, ChevronDown, Search } from "lucide-react";
import {
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { cn } from "@/lib/utils";

export interface SelectOption {
  value: string;
  label: string;
  hint?: string;
}

export interface SelectProps {
  id?: string;
  value: string;
  onValueChange: (value: string) => void;
  options: SelectOption[];
  placeholder?: string;
  disabled?: boolean;
  searchable?: boolean;
  searchPlaceholder?: string;
  className?: string;
  "aria-label"?: string;
  "aria-describedby"?: string;
}

const SELECT_OPEN_EVENT = "personal-hub-select-open";

function supportsAnchorPopover(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof CSS !== "undefined" &&
    typeof CSS.supports === "function" &&
    CSS.supports("anchor-name", "--hub-select-anchor") &&
    typeof HTMLElement !== "undefined" &&
    "showPopover" in HTMLElement.prototype
  );
}

// Accessible custom listbox without react-remove-scroll / runtime <style> injection.
// Uses native Popover Top Layer + static CSS Anchor Positioning to escape modal <dialog> clipping.
export function Select({
  id,
  value,
  onValueChange,
  options,
  placeholder = "请选择…",
  disabled = false,
  searchable = false,
  searchPlaceholder = "筛选选项…",
  className,
  "aria-label": ariaLabel,
  "aria-describedby": ariaDescribedBy,
}: SelectProps) {
  const [expanded, setOpen] = useState(false);
  const open = expanded && !disabled;
  if (disabled && expanded) setOpen(false);
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const [inDialog, setInDialog] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const listboxId = useId();
  const usePopover = useMemo(() => supportsAnchorPopover(), []);

  const selected = useMemo(
    () => options.find((opt) => opt.value === value),
    [options, value],
  );

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) return options;
    return options.filter(
      (opt) =>
        opt.label.toLowerCase().includes(needle) ||
        opt.value.toLowerCase().includes(needle) ||
        (opt.hint?.toLowerCase().includes(needle) ?? false),
    );
  }, [options, query]);

  useLayoutEffect(() => {
    const panel = panelRef.current;
    if (!usePopover || !panel) return;
    if (open) {
      if (!panel.matches(":popover-open")) {
        panel.showPopover();
      }
    } else if (panel.matches(":popover-open")) {
      panel.hidePopover();
    }
    return () => {
      if (panel.matches(":popover-open")) {
        panel.hidePopover();
      }
    };
  }, [open, usePopover]);

  useEffect(() => {
    if (!open) return;
    const onOtherOpen = (event: Event) => {
      const detail = (event as CustomEvent<{ id?: string }>).detail;
      if (detail?.id !== listboxId) {
        setOpen(false);
      }
    };
    const onPointerDown = (event: MouseEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        event.preventDefault();
        setOpen(false);
        triggerRef.current?.focus();
      }
    };
    window.addEventListener(SELECT_OPEN_EVENT, onOtherOpen);
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener(SELECT_OPEN_EVENT, onOtherOpen);
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, listboxId]);

  const openMenu = () => {
    window.dispatchEvent(
      new CustomEvent(SELECT_OPEN_EVENT, { detail: { id: listboxId } }),
    );
    setInDialog(Boolean(rootRef.current?.closest("dialog")));
    const idx = options.findIndex((opt) => opt.value === value);
    setQuery("");
    setActiveIndex(idx >= 0 ? idx : 0);
    setOpen(true);
    if (searchable) {
      queueMicrotask(() => searchRef.current?.focus());
    }
  };

  useEffect(() => {
    if (!open) return;
    const node = listRef.current?.querySelector<HTMLElement>(
      `[data-option-index="${activeIndex}"]`,
    );
    node?.scrollIntoView({ block: "nearest" });
  }, [activeIndex, open]);

  const choose = (opt: SelectOption) => {
    onValueChange(opt.value);
    setOpen(false);
    setQuery("");
    triggerRef.current?.focus();
  };

  const handleKeyDown = (event: KeyboardEvent) => {
    if (!open) {
      if (
        event.key === "ArrowDown" ||
        event.key === "ArrowUp" ||
        event.key === "Enter" ||
        event.key === " "
      ) {
        event.preventDefault();
        openMenu();
      }
      return;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActiveIndex((prev) =>
        filtered.length ? (prev + 1) % filtered.length : 0,
      );
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActiveIndex((prev) =>
        filtered.length ? (prev - 1 + filtered.length) % filtered.length : 0,
      );
    } else if (event.key === "Home") {
      event.preventDefault();
      setActiveIndex(0);
    } else if (event.key === "End") {
      event.preventDefault();
      setActiveIndex(Math.max(0, filtered.length - 1));
    } else if (event.key === "Enter" || (!searchable && event.key === " ")) {
      const target = filtered[activeIndex];
      if (target) {
        event.preventDefault();
        choose(target);
      }
    }
  };

  const panelBody = open ? (
    <div
      className={cn(
        "overflow-hidden rounded-xl border border-line-strong bg-elevated",
        "shadow-[0_12px_32px_rgba(4,7,13,0.55)]",
      )}
    >
      {searchable ? (
        <div className="border-b border-line-subtle p-2">
          <div className="relative flex items-center">
            <Search className="pointer-events-none absolute left-2.5 size-3.5 text-ink-muted" />
            <input
              ref={searchRef}
              type="search"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setActiveIndex(0);
              }}
              onKeyDown={handleKeyDown}
              placeholder={searchPlaceholder}
              className="h-8 w-full rounded-md border border-line bg-input pr-2.5 pl-8 text-xs text-ink placeholder:text-ink-muted focus-visible:border-accent focus-visible:outline-none"
            />
          </div>
        </div>
      ) : null}

      <div
        ref={listRef}
        id={listboxId}
        role="listbox"
        className="max-h-60 overflow-y-auto p-1"
      >
        {filtered.length === 0 ? (
          <p className="px-3 py-4 text-center text-xs text-ink-muted">
            没有匹配选项
          </p>
        ) : (
          filtered.map((opt, index) => {
            const isSelected = opt.value === value;
            const isActive = index === activeIndex;
            return (
              <button
                key={opt.value}
                type="button"
                role="option"
                tabIndex={-1}
                aria-selected={isSelected}
                data-option-index={index}
                onMouseEnter={() => setActiveIndex(index)}
                onClick={() => choose(opt)}
                className={cn(
                  "flex w-full cursor-pointer items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-left text-[13px] transition-colors",
                  isActive
                    ? "bg-accent-soft text-[#d4daff]"
                    : "text-ink-secondary hover:bg-surface-hover hover:text-ink",
                )}
              >
                <span className="min-w-0 truncate">
                  <span className="block truncate">{opt.label}</span>
                  {opt.hint ? (
                    <span className="block truncate text-[11px] text-ink-muted">
                      {opt.hint}
                    </span>
                  ) : null}
                </span>
                {isSelected ? (
                  <Check className="size-3.5 shrink-0 text-accent" />
                ) : null}
              </button>
            );
          })
        )}
      </div>
    </div>
  ) : null;

  return (
    <div
      ref={rootRef}
      className={cn("relative", className)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false);
      }}
      onKeyDown={(event) => {
        if (event.key === "Tab") setOpen(false);
      }}
    >
      <button
        ref={triggerRef}
        id={id}
        type="button"
        disabled={disabled}
        role="combobox"
        aria-expanded={open}
        aria-haspopup="listbox"
        aria-controls={listboxId}
        aria-label={ariaLabel}
        aria-describedby={ariaDescribedBy}
        onClick={() => {
          if (disabled) return;
          if (open) setOpen(false);
          else openMenu();
        }}
        onKeyDown={handleKeyDown}
        className={cn(
          "flex h-9 w-full cursor-pointer items-center justify-between gap-2 rounded-lg border border-line bg-input px-3 text-left text-[13px] text-ink",
          "transition-colors duration-150 hover:border-line-strong",
          "focus-visible:border-accent focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-ring/45",
          "disabled:cursor-not-allowed disabled:opacity-45",
          open && usePopover && "hub-select-anchor-active",
        )}
      >
        <span className={cn("truncate", !selected && "text-ink-muted")}>
          {selected ? selected.label : placeholder}
        </span>
        <ChevronDown
          className={cn(
            "size-4 shrink-0 text-ink-muted transition-transform duration-150",
            open && "rotate-180 text-ink",
          )}
        />
      </button>

      {usePopover ? (
        <div
          ref={panelRef}
          popover="manual"
          className="hub-select-popover"
        >
          {panelBody}
        </div>
      ) : open ? (
        <div
          className={cn(
            inDialog
              ? "mt-1.5 w-full"
              : "absolute top-[calc(100%+6px)] right-0 left-0 z-50",
          )}
        >
          {panelBody}
        </div>
      ) : null}
    </div>
  );
}
