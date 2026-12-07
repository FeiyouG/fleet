import { cva, type VariantProps } from "class-variance-authority";
import * as React from "react";
import { cn } from "@/lib/cn";

const button = cva(
  "no-drag inline-flex items-center justify-center gap-1.5 rounded-md text-[12px] font-medium transition-colors disabled:opacity-40 disabled:pointer-events-none focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-cyan-500 whitespace-nowrap",
  {
    variants: {
      variant: {
        default: "bg-zinc-100 text-zinc-900 hover:bg-white",
        secondary: "bg-zinc-800/80 text-zinc-200 hover:bg-zinc-700/80 border border-zinc-700/60",
        ghost: "text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800/70",
        danger: "bg-red-500/15 text-red-300 hover:bg-red-500/25 border border-red-500/30",
      },
      size: { sm: "h-7 px-2.5", md: "h-8 px-3", icon: "h-7 w-7" },
    },
    defaultVariants: { variant: "secondary", size: "sm" },
  },
);

export interface ButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement>,
    VariantProps<typeof button> {}

export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant, size, ...p }, ref) => (
    <button ref={ref} className={cn(button({ variant, size }), className)} {...p} />
  ),
);
Button.displayName = "Button";

export function Kbd({ children }: { children: React.ReactNode }) {
  return (
    <kbd className="rounded border border-zinc-700 bg-zinc-800/80 px-1 font-sans text-[10px] text-zinc-400">
      {children}
    </kbd>
  );
}
