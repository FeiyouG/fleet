// The agent's plan, live: the Plannotator page the agent serves, in the window, so you read,
// annotate and approve it here. A cloud plan (`remote:<port>`) is resolved to its private link.
import { useEffect, useState } from "react";
import { ExternalLink, RotateCw } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { actions } from "@/api/actions";
import { Button } from "./ui/button";

export function PlanView({ task, url }: { task: string; url: string }) {
  const [src, setSrc] = useState<string | null>(url.startsWith("remote:") ? null : url);
  const [err, setErr] = useState<string | null>(null);
  const [n, setN] = useState(0);
  useEffect(() => {
    if (!url.startsWith("remote:")) {
      setSrc(url);
      return;
    }
    actions.planUrl(task, url).then(setSrc, (e) => setErr(String(e)));
  }, [task, url]);
  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-2 border-b border-zinc-800/80 px-3 py-1 text-[11px] text-zinc-500">
        <span className="selectable truncate">{src ?? url}</span>
        <Button variant="ghost" size="icon" title="Reload" onClick={() => setN((x) => x + 1)}>
          <RotateCw size={12} />
        </Button>
        {src && (
          <Button variant="ghost" onClick={() => openUrl(src)}>
            <ExternalLink size={12} /> Open in browser
          </Button>
        )}
      </div>
      {err ? (
        <div className="p-4 text-[12px] text-red-400">{err}</div>
      ) : src ? (
        <iframe key={n} src={src} title="plan" className="min-h-0 flex-1 border-0 bg-white" />
      ) : (
        <div className="p-4 text-[12px] text-zinc-500">Opening the plan…</div>
      )}
    </div>
  );
}
