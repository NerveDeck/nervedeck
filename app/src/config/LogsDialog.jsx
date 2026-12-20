import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { FileText, FolderOpen, RefreshCw, Copy, Download } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { api } from "@/lib/tauri";
import { toast } from "@/lib/notifyToast";
import { strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { userError } from "@/lib/userError";

const s = strings.logs;

/// `[2026-11-27T06:46:07Z WARN  target] message`. Lines without that head (a backtrace, a
/// multi-line message) belong to the record above them and take its level.
const HEAD = /^\[\S+ (ERROR|WARN|INFO|DEBUG|TRACE)\s/;
const TONE = { ERROR: "text-destructive", WARN: "text-warning", DEBUG: "text-muted-foreground/70" };

function parse(text) {
  let level = "INFO";
  return text.split("\n").map((line, i) => {
    const m = HEAD.exec(line);
    if (m) level = m[1];
    return { i, line, level };
  });
}

/// Toolbar item: opens today's app log with Refresh, Copy, Save and Open folder. Only rendered
/// while Developer options is on.
export function LogsButton() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button variant="ghost" size="icon" title={s.button_title} aria-label={s.button_title} onClick={() => setOpen(true)}>
        <FileText />
      </Button>
      {open && <LogsDialog onClose={() => setOpen(false)} />}
    </>
  );
}

function LogsDialog({ onClose }) {
  const [log, setLog] = useState(null);
  const [error, setError] = useState(null);
  const [problemsOnly, setProblemsOnly] = useState(false);
  const box = useRef(null);

  const load = useCallback(async () => {
    try {
      setLog(await api.readAppLog());
      setError(null);
    } catch (e) {
      setError(userError(e));
    }
  }, []);
  useEffect(() => { load(); }, [load]);

  const lines = useMemo(() => {
    if (!log) return [];
    const all = parse(log.text.replace(/\n$/, ""));
    return problemsOnly ? all.filter((l) => l.level === "ERROR" || l.level === "WARN") : all;
  }, [log, problemsOnly]);

  // Newest at the bottom, like the file: open scrolled to it.
  useLayoutEffect(() => { if (box.current) box.current.scrollTop = box.current.scrollHeight; }, [lines]);

  const copy = async () => {
    try { await navigator.clipboard.writeText(log?.text ?? ""); toast.success(s.copied); }
    catch (e) { toast.error(userError(e)); }
  };
  const save = async () => {
    try {
      const path = await api.saveAppLog();
      if (path) toast.success(s.saved.replace("{path}", path));
    } catch (e) { toast.error(userError(e)); }
  };

  return (
    <Dialog open onOpenChange={(o) => { if (!o) onClose(); }}>
      <DialogContent className="flex h-[min(640px,85vh)] max-w-3xl flex-col gap-3">
        <DialogHeader>
          <DialogTitle>{s.title}</DialogTitle>
          <DialogDescription>{s.description}</DialogDescription>
        </DialogHeader>
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="outline" size="sm" onClick={load}><RefreshCw />{s.refresh}</Button>
          <Button variant="outline" size="sm" onClick={copy} disabled={!log?.text}><Copy />{s.copy}</Button>
          <Button variant="outline" size="sm" onClick={save} disabled={!log?.text}><Download />{s.save}</Button>
          <Button variant="outline" size="sm" onClick={() => api.openLogsFolder().catch((e) => toast.error(userError(e)))}><FolderOpen />{s.open_folder}</Button>
          <label className="ml-auto flex items-center gap-2 text-xs text-muted-foreground">
            <Switch checked={problemsOnly} onCheckedChange={setProblemsOnly} />{s.errors_only}
          </label>
        </div>
        <p className="text-xs text-muted-foreground">{log?.debug ? s.debug_on : s.debug_off}{log?.truncated ? ` ${s.truncated}` : ""}</p>
        <div ref={box} className="min-h-0 flex-1 overflow-auto rounded-lg border bg-muted/40 p-3 scroll-thin">
          {error ? (
            <p className="text-sm text-destructive">{s.failed.replace("{err}", error)}</p>
          ) : log && lines.length === 0 ? (
            <p className="py-8 text-center text-sm text-muted-foreground">{s.empty}</p>
          ) : (
            <pre className="whitespace-pre-wrap break-all font-mono text-[11px] leading-relaxed select-text">
              {lines.map((l) => <div key={l.i} className={cn(TONE[l.level])}>{l.line || " "}</div>)}
            </pre>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
