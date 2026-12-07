import * as T from "@radix-ui/react-tabs";
import { cn } from "@/lib/cn";

export const Tabs = T.Root;
export const TabsContent = T.Content;

export function TabsList({ className, ...p }: T.TabsListProps) {
  return (
    <T.List
      className={cn("flex items-center gap-0.5 border-b border-zinc-800 px-3", className)}
      {...p}
    />
  );
}

export function TabsTrigger({ className, ...p }: T.TabsTriggerProps) {
  return (
    <T.Trigger
      className={cn(
        "relative -mb-px flex h-8 items-center gap-1.5 border-b-2 border-transparent px-2.5 text-[12px] text-zinc-500 hover:text-zinc-200 data-[state=active]:border-cyan-400 data-[state=active]:text-zinc-100",
        className,
      )}
      {...p}
    />
  );
}
