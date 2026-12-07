import { cn } from "@/lib/cn";
import { useApp } from "@/state";

export function Toasts() {
  const { toasts } = useApp();
  return (
    <div className="pointer-events-none fixed bottom-20 right-4 z-50 flex w-[360px] flex-col gap-1.5">
      {toasts.map((t) => (
        <div
          key={t.id}
          className={cn(
            "selectable whitespace-pre-wrap rounded-md border px-3 py-2 text-[12px] shadow-lg",
            t.error ? "border-red-500/40 bg-red-950/90 text-red-200" : "border-zinc-700 bg-zinc-900/95 text-zinc-200",
          )}
        >
          {t.text}
        </div>
      ))}
    </div>
  );
}
