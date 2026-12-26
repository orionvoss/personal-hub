import { cn } from "@/lib/utils";

export function Switch({
  className,
  checked,
  onCheckedChange,
  ...props
}: {
  className?: string;
  "aria-label"?: string;
  checked: boolean;
  disabled?: boolean;
  onCheckedChange: (checked: boolean) => void;
}) {
  const state = checked ? "checked" : "unchecked";
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      data-state={state}
      onClick={() => onCheckedChange(!checked)}
      className={cn(
        "peer inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-full border border-line bg-input p-0.5 transition-colors",
        "data-[state=checked]:border-accent data-[state=checked]:bg-accent",
        "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
        "disabled:cursor-not-allowed disabled:opacity-45",
        className,
      )}
      {...props}
    >
      <span
        data-state={state}
        className={cn(
          "pointer-events-none block size-3.5 rounded-full bg-ink shadow-sm transition-transform duration-150",
          "data-[state=checked]:translate-x-4 data-[state=checked]:bg-accent-ink",
        )}
      />
    </button>
  );
}
