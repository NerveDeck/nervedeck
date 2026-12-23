// A plugin action's own settings page (the Stream Deck Property Inspector), framed in the editor.
// The host serves it from a loopback port and the page talks to its plugin over its own socket, so
// nothing passes through this window. Sandboxed: it can't navigate or script the window around it.
import { useEffect, useRef, useState } from "react";
import { KnobLoader } from "@/components/KnobLoader";
import { api } from "@/lib/tauri";
import { strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { userError } from "@/lib/userError";

/// A just-added item is saved shortly after the edit; the page loads once the host knows it. Also
/// keeps arrowing across items from starting a page on each.
const LOAD_DELAY_MS = 300;

/// The frame is as tall as its page (which the host's script reports), so the dock scrolls as one.
/// The cap stops a page sized from its own viewport from growing for ever.
const DEFAULT_HEIGHT = 240;
const MAX_HEIGHT = 1600;

export function PluginSettingsFrame({ pluginId, actionId, instanceId, className }) {
  const key = `${pluginId}/${actionId}/${instanceId}`;
  const [page, setPage] = useState({ key: null });
  const [height, setHeight] = useState({ key: null });
  const frame = useRef(null);

  useEffect(() => {
    const onMessage = (e) => {
      const h = e.data?.ndPiHeight;
      // Once a page has outgrown the frame it stays scrollable: the frame is made anew for that, and
      // must not be again as the new one grows.
      if (e.source === frame.current?.contentWindow && h > 0) setHeight((was) => ({ key, px: Math.min(h, MAX_HEIGHT), capped: h >= MAX_HEIGHT || (was.key === key && !!was.capped) }));
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [key]);

  useEffect(() => {
    let live = true;
    const timer = setTimeout(() => {
      api.pluginSettingsUrl(pluginId, actionId, instanceId)
        .then((url) => live && setPage({ key, url }))
        .catch((e) => live && setPage({ key, error: userError(e) }));
    }, LOAD_DELAY_MS);
    return () => { live = false; clearTimeout(timer); };
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps

  const ready = page.key === key;
  const capped = height.key === key && !!height.capped;
  return (
    // Settings pages are drawn for a dark host (the Stream Deck app), in either appearance.
    <div className={cn("relative flex min-w-0 shrink-0 overflow-hidden bg-[#2d2d2d]", className)}
      style={{ height: (height.key === key && height.px) || DEFAULT_HEIGHT }}>
      {ready && page.url ? (
        // `color-scheme: normal`: a page without its own background shows this one, not white.
        // No scrollbar while the frame fits its page: one drawn over a rounding error narrows the
        // page, which changes its height again. (Engines read `scrolling` as the frame is made.)
        <iframe ref={frame} key={`${page.url} ${capped}`} src={page.url} scrolling={capped ? "auto" : "no"} title={strings.sliceConfig.plugin_settings_title}
          sandbox="allow-scripts allow-same-origin allow-forms allow-popups allow-modals"
          className="size-full border-0" style={{ colorScheme: "normal" }} />
      ) : ready ? (
        <p className="m-auto max-w-sm select-text p-4 text-center text-xs text-red-300">{page.error}</p>
      ) : (
        <span className="m-auto"><KnobLoader size={24} /></span>
      )}
    </div>
  );
}
