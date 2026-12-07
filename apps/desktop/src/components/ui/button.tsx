import { cva, type VariantProps } from "class-variance-authority";
import * as React from "react";
import { cn } from "@/lib/cn";

const button = cva(
  "inline-flex select-none items-center justify-center gap-2 whitespace-nowrap rounded-full font-medium transition-[background,color,border-color,box-shadow] duration-100 disabled:pointer-events-none disabled:opacity-35 [&_svg]:shrink-0",
  {
    variants: {
      variant: {
        // The one loud button on a screen.
        default:
          "bg-primary text-on-primary hover:bg-primary-hover shadow-[0_1px_2px_rgb(0_0_0/0.25)]",
        secondary: "border border-line-strong bg-raised text-ink hover:bg-hover hover:border-line-strong",
        ghost: "text-ink-2 hover:bg-hover hover:text-ink",
        danger: "border border-line-strong text-bad hover:bg-[color-mix(in_srgb,var(--bad)_10%,transparent)]",
      },
      size: {
        sm: "h-8 px-3.5 text-[13.5px]",
        md: "h-9 px-4 text-[14px]",
        icon: "h-8 w-8 text-[13px]",
      },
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

export function Kbd({ children, className }: { children: React.ReactNode; className?: string }) {
  return (
    <kbd
      className={cn(
        "inline-flex h-[20px] min-w-[20px] items-center justify-center rounded-[5px] border border-line-strong px-1.5 font-mono text-[12px] leading-none text-ink-3",
        className,
      )}
    >
      {children}
    </kbd>
  );
}
