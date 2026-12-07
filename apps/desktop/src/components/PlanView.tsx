// The agent's plan, live: the Plannotator page the agent serves, in the window, so you read,
// annotate and approve it here. A cloud plan (`remote:<port>`) is resolved to its private link.
import { useEffect, useState } from "react";
import { ExternalLink, RotateCw } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { actions } from "@/api/actions";
import { Button } from "./ui/button";
import { Empty } from "./TaskDetail";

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
      <div className="flex items-center gap-2 px-8 py-2">
        <span className="flex items-center gap-1.5 text-[13px] font-medium text-ink-2"><span className="lamp-info beacon h-[6px] w-[6px] rounded-full bg-scan" />Live plan</span>
        <span className="selectable truncate font-mono text-[12.5px] text-ink-3">{src ?? url}</span>
        <span className="flex-1" />
        <Button variant="ghost" size="icon" title="Reload" onClick={() => setN((x) => x + 1)}>
          <RotateCw size={14} strokeWidth={1.75} />
        </Button>
        {src && (
          <Button variant="ghost" onClick={() => openUrl(src)}>
            <ExternalLink size={14} strokeWidth={1.75} /> Browser
          </Button>
        )}
      </div>
      <div className="mx-8 mb-4 min-h-0 flex-1 overflow-hidden rounded-[14px] border border-line bg-white">
        {err ? (
          <div className="p-4 text-[14px] text-bad">{err}</div>
        ) : src ? (
          <iframe key={n} src={src} title="plan" className="h-full w-full border-0" />
        ) : (
          <Empty text="Opening the plan…" />
        )}
      </div>
    </div>
  );
}
