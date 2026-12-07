import * as D from "@radix-ui/react-dialog";
import * as React from "react";
import { cn } from "@/lib/cn";

export function Dialog({
  open,
  onOpenChange,
  title,
  description,
  children,
  className,
}: {
  open: boolean;
  onOpenChange: (v: boolean) => void;
  title: string;
  description?: string;
  children: React.ReactNode;
  className?: string;
}) {
  return (
    <D.Root open={open} onOpenChange={onOpenChange}>
      <D.Portal>
        <D.Overlay className="fixed inset-0 z-40 bg-black/50 backdrop-blur-[2px]" />
        <D.Content
          className={cn(
            "fixed left-1/2 top-[12%] z-50 w-[560px] max-w-[92vw] -translate-x-1/2 rounded-xl border border-zinc-800 bg-zinc-900 p-4 shadow-2xl outline-none",
            className,
          )}
        >
          <D.Title className="text-[14px] font-semibold text-zinc-100">{title}</D.Title>
          {description ? (
            <D.Description className="mt-1 text-[12px] text-zinc-400">{description}</D.Description>
          ) : (
            <D.Description className="sr-only">{title}</D.Description>
          )}
          <div className="mt-3">{children}</div>
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}

export const inputClass =
  "w-full rounded-md border border-zinc-700/70 bg-zinc-950/60 px-2.5 py-1.5 text-[12px] text-zinc-100 placeholder:text-zinc-600 outline-none focus:border-cyan-600";

export function Field({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <label className="flex flex-col gap-1">
      <span className="text-[11px] font-medium uppercase tracking-wide text-zinc-500">{label}</span>
      {children}
    </label>
  );
}
