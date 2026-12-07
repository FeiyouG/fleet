import * as D from "@radix-ui/react-dialog";
import * as React from "react";
import { cn } from "@/lib/cn";

export function Dialog({
  open,
  onOpenChange,
  title,
  description,
  eyebrow,
  children,
  className,
}: {
  open: boolean;
  onOpenChange: (v: boolean) => void;
  title: string;
  description?: string;
  /** The small instrument label above the title. */
  eyebrow?: string;
  children: React.ReactNode;
  className?: string;
}) {
  return (
    <D.Root open={open} onOpenChange={onOpenChange}>
      <D.Portal>
        <D.Overlay className="fixed inset-0 z-40 bg-[rgb(4_5_7/0.55)] backdrop-blur-[6px]" />
        <D.Content
          className={cn(
            "rise fixed left-1/2 top-[11%] z-50 w-[600px] max-w-[92vw] -translate-x-1/2 rounded-[16px] border border-line bg-raised shadow-pop outline-none",
            className,
          )}
        >
          <div className="px-6 pt-5">
            {eyebrow && <div className="mb-1 text-[13px] text-ink-3">{eyebrow}</div>}
            <D.Title className="text-[20px] font-semibold tracking-[-0.02em] text-ink">{title}</D.Title>
            {description ? (
              <D.Description className="mt-1 text-[14px] text-ink-2">{description}</D.Description>
            ) : (
              <D.Description className="sr-only">{title}</D.Description>
            )}
          </div>
          <div className="px-6 pb-5 pt-4">{children}</div>
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}

export const inputClass =
  "w-full rounded-[9px] border border-line-strong bg-sunken px-3 py-2 text-[14px] text-ink placeholder:text-ink-3 outline-none transition-[border-color,box-shadow] focus:border-focus focus:shadow-[0_0_0_3px_color-mix(in_srgb,var(--focus)_22%,transparent)]";

export function Field({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <label className="flex flex-col gap-1.5">
      <span className="text-[13px] font-medium text-ink-2">{label}</span>
      {children}
    </label>
  );
}

/** The footer row every dialog ends with: a hint on the left, buttons on the right. */
export function DialogFoot({ hint, children }: { hint?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="-mx-6 -mb-5 mt-5 flex items-center justify-end gap-2 border-t border-line px-6 py-3.5">
      {hint && <span className="mr-auto text-[13px] text-ink-3">{hint}</span>}
      {children}
    </div>
  );
}
