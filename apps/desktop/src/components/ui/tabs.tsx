import * as T from "@radix-ui/react-tabs";
import { cn } from "@/lib/cn";

export const Tabs = T.Root;
export const TabsContent = T.Content;

export function TabsList({ className, ...p }: T.TabsListProps) {
  return <T.List className={cn("flex items-end gap-6 border-b border-line px-8", className)} {...p} />;
}

export function TabsTrigger({ className, ...p }: T.TabsTriggerProps) {
  return (
    <T.Trigger
      className={cn(
        "relative -mb-px flex h-11 items-center gap-2 border-b-[1.5px] border-transparent text-[14px] font-medium text-ink-3 transition-colors hover:text-ink-2 disabled:opacity-40 disabled:hover:text-ink-3 data-[state=active]:border-ink data-[state=active]:text-ink",
        className,
      )}
      {...p}
    />
  );
}
