// ⌘+ / ⌘− / ⌘0 scale the whole window, like a browser, and the level is remembered.
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { inTauri } from "@/api/shell";

const KEY = "fleet.zoom";
const STEPS = [0.8, 0.9, 1, 1.1, 1.2, 1.35, 1.5];

export function zoomLevel(): number {
  const z = Number(localStorage.getItem(KEY));
  return STEPS.includes(z) ? z : 1;
}

export function applyZoom(z: number) {
  localStorage.setItem(KEY, String(z));
  if (inTauri()) void getCurrentWebview().setZoom(z).catch(() => {});
  else (document.documentElement.style as CSSStyleDeclaration & { zoom: string }).zoom = String(z);
}

/** One step bigger (+1), smaller (−1), or back to 100% (0). */
export function zoomBy(d: -1 | 0 | 1) {
  const i = STEPS.indexOf(zoomLevel());
  applyZoom(d === 0 ? 1 : STEPS[Math.max(0, Math.min(STEPS.length - 1, i + d))]);
}
