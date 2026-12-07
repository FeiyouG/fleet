import { cn } from "@/lib/cn";
import { useApp } from "@/state";

export function Toasts() {
  const { toasts } = useApp();
  return (
    <div className="pointer-events-none fixed bottom-12 right-5 z-50 flex w-[380px] flex-col gap-2">
      {toasts.map((t) => (
        <div
          key={t.id}
          className="rise selectable pointer-events-auto flex gap-3 rounded-[14px] border border-line bg-raised px-4 py-3 text-[14px] text-ink shadow-pop"
        >
          <span className={cn("mt-[7px] h-1.5 w-1.5 shrink-0 rounded-full", t.error ? "bg-bad" : "bg-ok")} />
          <span className="min-w-0 whitespace-pre-wrap break-words">{t.text}</span>
        </div>
      ))}
    </div>
  );
}
