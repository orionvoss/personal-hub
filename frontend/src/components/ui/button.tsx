import { Slot } from "@radix-ui/react-slot";
import { cva, type VariantProps } from "class-variance-authority";
import type { ButtonHTMLAttributes, Ref } from "react";
import { cn } from "@/lib/utils";

const buttonVariants = cva(
  [
    "inline-flex shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-lg text-[13px] font-medium",
    "transition-[background-color,border-color,color,box-shadow,transform] duration-150 select-none cursor-pointer",
    "active:scale-[0.98] disabled:pointer-events-none disabled:opacity-45 disabled:active:scale-100",
    "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
    "[&_svg]:pointer-events-none [&_svg]:shrink-0",
  ],
  {
    variants: {
      variant: {
        primary:
          "border border-transparent bg-accent text-accent-ink shadow-[0_1px_2px_rgba(0,0,0,0.28)] hover:bg-accent-hover",
        secondary:
          "border border-line-subtle bg-elevated text-ink hover:border-line hover:bg-[#273247]",
        outline:
          "border border-line bg-surface/80 text-ink hover:border-line-strong hover:bg-surface-hover",
        ghost:
          "border border-transparent bg-transparent text-ink-secondary hover:bg-surface-hover hover:text-ink",
        subtle:
          "border border-accent/20 bg-accent-soft text-[#c9d0ff] hover:border-accent/40 hover:bg-[#2f3960]",
        destructive:
          "border border-danger/35 bg-danger-soft text-danger hover:border-danger/55 hover:bg-[#411f28]",
      },
      size: {
        sm: "h-8 px-2.5 text-xs [&_svg]:size-3.5",
        md: "h-9 px-3.5 [&_svg]:size-4",
        lg: "h-10 px-4 text-sm [&_svg]:size-4",
        icon: "size-9 p-0 [&_svg]:size-4",
        "icon-sm": "size-8 p-0 [&_svg]:size-3.5",
      },
    },
    defaultVariants: {
      variant: "secondary",
      size: "md",
    },
  },
);

export interface ButtonProps
  extends ButtonHTMLAttributes<HTMLButtonElement>,
    VariantProps<typeof buttonVariants> {
  asChild?: boolean;
  ref?: Ref<HTMLButtonElement>;
}

export function Button({
  className,
  variant,
  size,
  asChild = false,
  type = "button",
  ref,
  ...props
}: ButtonProps) {
  const Comp = asChild ? Slot : "button";
  return (
    <Comp
      ref={ref}
      type={asChild ? undefined : type}
      className={cn(buttonVariants({ variant, size }), className)}
      {...props}
    />
  );
}
