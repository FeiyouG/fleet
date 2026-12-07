// xterm.js on a PTY in the app shell (src-tauri/src/terminal.rs).
import { useEffect, useRef } from "react";
import { Terminal as XTerm } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { listen } from "@tauri-apps/api/event";
import { actions, type TermSpec } from "@/api/actions";

let seq = 0;

function decode(b64: string): Uint8Array {
  const s = atob(b64);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

export function Terminal({ spec, active }: { spec: TermSpec; active: boolean }) {
  const el = useRef<HTMLDivElement>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const idRef = useRef<string>("");
  useEffect(() => {
    const id = `t${++seq}`;
    idRef.current = id;
    const term = new XTerm({
      fontFamily: '"SF Mono", "JetBrains Mono", Menlo, monospace',
      fontSize: 12,
      cursorBlink: true,
      allowProposedApi: true,
      theme: { background: "#0b0d10", foreground: "#e4e4e7", cursor: "#67e8f9" },
    });
    const fit = new FitAddon();
    fitRef.current = fit;
    term.loadAddon(fit);
    term.open(el.current!);
    fit.fit();
    const unlisten = [
      listen<{ id: string; data: string }>("pty://data", (e) => {
        if (e.payload.id === id) term.write(decode(e.payload.data));
      }),
      listen<string>("pty://exit", (e) => {
        if (e.payload === id) term.write("\r\n\x1b[90m[detached]\x1b[0m\r\n");
      }),
    ];
    const input = term.onData((d) => void actions.ptyWrite(id, d));
    const resize = term.onResize(({ cols, rows }) => void actions.ptyResize(id, cols, rows));
    actions.ptyOpen(id, spec, term.cols, term.rows).catch((e) => term.write(`\x1b[31m${e}\x1b[0m\r\n`));
    const ro = new ResizeObserver(() => {
      try {
        fit.fit();
      } catch {
        // hidden: no size yet
      }
    });
    ro.observe(el.current!);
    term.focus();
    return () => {
      ro.disconnect();
      input.dispose();
      resize.dispose();
      unlisten.forEach((u) => u.then((f) => f()));
      void actions.ptyClose(id);
      term.dispose();
    };
    // The spec is fixed per mount (the parent keys the component).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    if (active) setTimeout(() => fitRef.current?.fit(), 0);
  }, [active]);
  return <div ref={el} className="h-full w-full bg-[#0b0d10] p-1" />;
}
