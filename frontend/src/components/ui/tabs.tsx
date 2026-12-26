import * as TabsPrimitive from "@radix-ui/react-tabs";
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

export const Tabs = TabsPrimitive.Root;

// Radix supplies inline focus and animation styles. Keep its keyboard
// behavior, but let the static stylesheet control presentation.
function TabContainer({ style: _style, ...props }: ComponentProps<"div">) {
  return <div {...props} />;
}

export function TabsList({
  children,
  className,
  ...props
}: ComponentProps<typeof TabsPrimitive.List>) {
  return (
    <TabsPrimitive.List
      className={cn(
        "inline-flex items-center gap-1 rounded-lg border border-line-subtle bg-input p-1 outline-none",
        className,
      )}
      {...props}
      asChild
    >
      <TabContainer>{children}</TabContainer>
    </TabsPrimitive.List>
  );
}

export function TabsTrigger({
  className,
  ...props
}: ComponentProps<typeof TabsPrimitive.Trigger>) {
  return (
    <TabsPrimitive.Trigger
      className={cn(
        "inline-flex cursor-pointer items-center justify-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium text-ink-secondary transition-all",
        "hover:text-ink data-[state=active]:bg-elevated data-[state=active]:text-ink data-[state=active]:shadow-sm",
        "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
        "disabled:pointer-events-none disabled:opacity-45",
        className,
      )}
      {...props}
    />
  );
}

export function TabsContent({
  children,
  className,
  ...props
}: ComponentProps<typeof TabsPrimitive.Content>) {
  return (
    <TabsPrimitive.Content
      className={cn("mt-3 focus-visible:outline-none", className)}
      {...props}
      asChild
    >
      <TabContainer>{children}</TabContainer>
    </TabsPrimitive.Content>
  );
}
