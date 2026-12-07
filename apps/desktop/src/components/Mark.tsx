// The fleet mark: a lead ship and two wing ships in formation, in the text colour. The wings
// sit back, so the mark reads as one shape at 16 px. Same geometry as src-tauri/icons/icon.svg.
export const LEAD = "M12 2.5 16.6 13.6 12 11.1 7.4 13.6Z";
export const WINGS = [
  "M5.2 13.4 7.7 19.6 5.2 18.2 2.7 19.6Z",
  "M18.8 13.4 21.3 19.6 18.8 18.2 16.3 19.6Z",
];

export function Mark({ size = 20, className }: { size?: number; className?: string }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" className={className} aria-hidden>
      <path d={LEAD} fill="currentColor" />
      {WINGS.map((d) => (
        <path key={d} d={d} fill="currentColor" opacity={0.42} />
      ))}
    </svg>
  );
}

export function Wordmark() {
  return (
    <span className="flex items-center gap-2 text-ink">
      <Mark size={19} />
      <span className="text-[16px] font-semibold tracking-[-0.03em]">fleet</span>
    </span>
  );
}

/** Empty states: the mark inside faint range rings, like a quiet scope. */
export function Scope({ title, body }: { title: string; body?: React.ReactNode }) {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-6 text-center">
      <div className="relative grid h-[200px] w-[200px] place-items-center text-ink">
        {[200, 140, 80].map((s, i) => (
          <span
            key={s}
            className="absolute rounded-full border border-line"
            style={{ width: s, height: s, opacity: 1 - i * 0.15 }}
          />
        ))}
        <span className="absolute h-px w-[200px] bg-gradient-to-r from-transparent via-line-strong to-transparent" />
        <span className="absolute h-[200px] w-px bg-gradient-to-b from-transparent via-line-strong to-transparent" />
        <span className="relative rounded-full bg-canvas p-3">
          <Mark size={30} />
        </span>
      </div>
      <div>
        <div className="text-[17px] font-semibold tracking-[-0.02em] text-ink">{title}</div>
        {body && <div className="mt-1.5 text-[14px] text-ink-3">{body}</div>}
      </div>
    </div>
  );
}
