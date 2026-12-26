import {
  AlertTriangle,
  CheckCircle2,
  Info,
  X,
  XCircle,
} from "lucide-react";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import type { ToastItem, ToastTone } from "@/core/types";
import { cn } from "@/lib/utils";

const toneStyles: Record<ToastTone, { box: string; icon: typeof Info }> = {
  info: {
    box: "border-accent/35 bg-elevated text-ink",
    icon: Info,
  },
  success: {
    box: "border-success/35 bg-success-soft/95 text-[#c8f5e5]",
    icon: CheckCircle2,
  },
  warning: {
    box: "border-warning/35 bg-warning-soft/95 text-[#f7dfb4]",
    icon: AlertTriangle,
  },
  error: {
    box: "border-danger/40 bg-danger-soft/95 text-[#fad0d7]",
    icon: XCircle,
  },
};

export function ToastViewport({
  toasts,
  onDismiss,
}: {
  toasts: ToastItem[];
  onDismiss: (id: number) => void;
}) {
  const [host, setHost] = useState<Element>(document.body);
  const viewport = useRef<HTMLDivElement>(null);
  const visible = toasts.length > 0;

  // A modal makes siblings inert, even when they are in the top layer.
  useLayoutEffect(() => {
    if (!visible) return;
    const update = () => {
      const modals = document.querySelectorAll("dialog[open]");
      setHost(document.activeElement?.closest("dialog[open]") ??
        modals[modals.length - 1] ?? document.body);
    };
    const observer = new MutationObserver(update);
    observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: ["open"], childList: true });
    queueMicrotask(update);
    return () => observer.disconnect();
  }, [visible]);

  useLayoutEffect(() => {
    const node = viewport.current;
    if (node?.isConnected && node.showPopover && !node.matches(":popover-open")) {
      node.showPopover();
    }
  }, [host, visible]);

  if (!visible) return null;
  return createPortal(
    <div
      ref={viewport}
      popover="manual"
      aria-live="polite"
      aria-label="系统通知"
      className="pointer-events-none fixed inset-auto right-4 bottom-4 z-[60] m-0 border-0 bg-transparent p-0 flex w-[min(360px,calc(100vw-32px))] flex-col gap-2"
    >
      {toasts.map((item) => {
        const config = toneStyles[item.tone];
        const Icon = config.icon;
        return (
          <div
            key={item.id}
            role={item.tone === "error" ? "alert" : "status"}
            className={cn(
              "pointer-events-auto flex items-start gap-2.5 rounded-xl border px-3.5 py-3 shadow-[0_10px_28px_rgba(4,7,13,0.55)]",
              config.box,
            )}
          >
            <Icon className="mt-0.5 size-4 shrink-0" />
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-medium leading-snug">{item.title}</p>
              {item.description ? (
                <p className="mt-0.5 text-xs leading-relaxed opacity-85">
                  {item.description}
                </p>
              ) : null}
            </div>
            <button
              type="button"
              aria-label="关闭通知"
              onClick={() => onDismiss(item.id)}
              className="cursor-pointer rounded-md p-0.5 opacity-70 transition-opacity hover:opacity-100"
            >
              <X className="size-3.5" />
            </button>
          </div>
        );
      })}
    </div>,
    host,
  );
}

export function StatusBanner({
  tone,
  children,
  action,
  className,
}: {
  tone: ToastTone;
  children: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  const styles = {
    info: "border-accent/25 bg-accent-soft/65 text-[#cfd6ff]",
    success: "border-success/25 bg-success-soft text-[#b8f0dc]",
    warning: "border-warning/30 bg-warning-soft text-[#f2d6a0]",
    error: "border-danger/35 bg-danger-soft text-[#f8c4cd]",
  }[tone];
  return (
    <div
      role={tone === "error" ? "alert" : "status"}
      className={cn(
        "flex flex-wrap items-center justify-between gap-3 rounded-xl border px-4 py-2.5 text-[13px]",
        styles,
        className,
      )}
    >
      <div className="min-w-0 flex-1">{children}</div>
      {action ? <div className="shrink-0">{action}</div> : null}
    </div>
  );
}
