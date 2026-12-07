// xterm.js on a PTY in the app shell (src-tauri/src/terminal.rs).
import { useEffect, useRef } from "react";
import { Terminal as XTerm } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { listen } from "@tauri-apps/api/event";
import { actions, type TermSpec } from "@/api/actions";

let seq = 0;

/** The terminal follows the app's tokens (light or dark), with the ANSI colours tuned to them. */
function themeFromTokens() {
  const v = (n: string) => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
  const dark = matchMedia("(prefers-color-scheme: dark)").matches;
  return {
    background: v("--term-bg"),
    foreground: v("--ink"),
    cursor: v("--ink"),
    cursorAccent: v("--term-bg"),
    selectionBackground: dark ? "rgba(255,91,31,0.28)" : "rgba(228,71,12,0.18)",
    black: dark ? "#2c2f36" : "#15161a",
    brightBlack: v("--ink-3"),
    red: v("--bad"),
    brightRed: v("--bad"),
    green: v("--ok"),
    brightGreen: v("--ok"),
    yellow: v("--term-yellow"),
    brightYellow: v("--term-yellow"),
    blue: dark ? "#7fa8ff" : "#2f5bd3",
    brightBlue: dark ? "#9dbcff" : "#3b6ae0",
    magenta: v("--merged"),
    brightMagenta: v("--merged"),
    cyan: v("--scan"),
    brightCyan: v("--scan"),
    white: dark ? "#c9c6bf" : "#5c5b56",
    brightWhite: v("--ink"),
  };
}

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
      fontFamily: '"Geist Mono Variable", "SF Mono", Menlo, monospace',
      fontSize: 13.5,
      lineHeight: 1.25,
      cursorBlink: true,
      allowProposedApi: true,
      theme: themeFromTokens(),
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
    // Opening can take a moment (an address is resolved first). A view closed before its
    // terminal opened must still close it, or a hidden client stays attached.
    let closed = false;
    actions
      .ptyOpen(id, spec, term.cols, term.rows)
      .then(() => {
        if (closed) void actions.ptyClose(id);
      })
      .catch((e) => {
        if (!closed) term.write(`\x1b[31m${e}\x1b[0m\r\n`);
      });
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
      closed = true;
      void actions.ptyClose(id);
      term.dispose();
    };
    // The spec is fixed per mount (the parent keys the component).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    if (active) setTimeout(() => fitRef.current?.fit(), 0);
  }, [active]);
  return <div ref={el} className="h-full w-full px-3 py-2" />;
}
