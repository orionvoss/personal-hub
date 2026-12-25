import type { InputHTMLAttributes, ReactNode, Ref } from "react";
import { cn } from "@/lib/utils";

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  leadingIcon?: ReactNode;
  ref?: Ref<HTMLInputElement>;
}

export function Input({
  className,
  leadingIcon,
  type = "text",
  ref,
  ...props
}: InputProps) {
  if (leadingIcon) {
    return (
      <div className="relative flex w-full items-center">
        <span className="pointer-events-none absolute left-3 flex items-center text-ink-muted [&_svg]:size-4">
          {leadingIcon}
        </span>
        <input
          ref={ref}
          type={type}
          className={cn(
            "flex h-9 w-full rounded-lg border border-line bg-input py-2 pr-3 pl-9 text-[13px] text-ink placeholder:text-ink-muted",
            "transition-colors duration-150 hover:border-line-strong",
            "focus-visible:border-accent focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-ring/45",
            "disabled:cursor-not-allowed disabled:opacity-45",
            className,
          )}
          {...props}
        />
      </div>
    );
  }
  return (
    <input
      ref={ref}
      type={type}
      className={cn(
        "flex h-9 w-full rounded-lg border border-line bg-input px-3 py-2 text-[13px] text-ink placeholder:text-ink-muted",
        "transition-colors duration-150 hover:border-line-strong",
        "focus-visible:border-accent focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-ring/45",
        "disabled:cursor-not-allowed disabled:opacity-45",
        className,
      )}
      {...props}
    />
  );
}
