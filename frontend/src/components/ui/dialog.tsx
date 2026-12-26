import { X } from "lucide-react";
import { useEffect, useRef, type ReactNode } from "react";
import { cn } from "@/lib/utils";
import { Button } from "./button";

export interface DialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  titleId?: string;
  children: ReactNode;
  footer?: ReactNode;
  className?: string;
  closeOnBackdrop?: boolean;
}

// Built on native <dialog> showModal() for strict CSP (zero runtime <style> injection).
export function Dialog({
  open,
  onOpenChange,
  title,
  description,
  titleId,
  children,
  footer,
  className,
  closeOnBackdrop = true,
}: DialogProps) {
  const ref = useRef<HTMLDialogElement>(null);

  const backdropPress = useRef(false);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  return (
    <dialog
      ref={ref}
      aria-labelledby={titleId}
      className={cn("hub-dialog w-[min(560px,calc(100vw-24px))]", className)}
      onCancel={(event) => {
        event.preventDefault();
        onOpenChange(false);
      }}
      onClose={() => {
        if (open) onOpenChange(false);
      }}
      onPointerDown={(event) => {
        backdropPress.current = event.target === event.currentTarget && event.button === 0;
      }}
      onPointerUp={(event) => {
        backdropPress.current &&= event.target === event.currentTarget;
      }}
      onClick={(event) => {
        if (closeOnBackdrop && backdropPress.current && event.target === event.currentTarget) {
          onOpenChange(false);
        }
      }}
    >
      {open ? (
        <div className="flex max-h-[calc(100dvh-32px)] flex-col rounded-[14px]">
          <header className="flex shrink-0 items-start justify-between gap-4 rounded-t-[14px] border-b border-line-subtle px-5 py-4">
            <div className="min-w-0">
              <h2
                id={titleId}
                className="text-base font-semibold tracking-tight text-ink"
              >
                {title}
              </h2>
              {description ? (
                <p className="mt-1 text-xs leading-relaxed text-ink-secondary">
                  {description}
                </p>
              ) : null}
            </div>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="关闭对话框"
              onClick={() => onOpenChange(false)}
              className="-mr-1 -mt-0.5 text-ink-muted hover:text-ink"
            >
              <X />
            </Button>
          </header>
          <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
            {children}
          </div>
          {footer ? (
            <footer className="flex shrink-0 items-center justify-end gap-2 rounded-b-[14px] border-t border-line-subtle bg-sidebar/60 px-5 py-3">
              {footer}
            </footer>
          ) : null}
        </div>
      ) : null}
    </dialog>
  );
}
