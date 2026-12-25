import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

export function EmptyState({
  icon,
  title,
  description,
  action,
  className,
}: {
  icon?: ReactNode;
  title: string;
  description?: string;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "flex flex-col items-center justify-center rounded-lg border border-dashed border-line px-4 py-8 text-center",
        className,
      )}
    >
      {icon ? (
        <div className="mb-2.5 flex size-9 items-center justify-center rounded-lg border border-line-subtle bg-elevated text-ink-muted [&_svg]:size-4">
          {icon}
        </div>
      ) : null}
      <p className="text-[13px] font-medium text-ink-secondary">{title}</p>
      {description ? (
        <p className="mt-1 max-w-sm text-xs leading-relaxed text-ink-muted">
          {description}
        </p>
      ) : null}
      {action ? <div className="mt-3.5">{action}</div> : null}
    </div>
  );
}
