// While a binding is being recorded the back end listens to the devices themselves, but the window
// still gets every key too: Ctrl+1 would change the page, Tab move on and Enter press the button again.
import { useEffect } from "react";

const EVENTS = ["keydown", "keypress", "keyup"];
/// The recorded keys are still going up when the recording ends.
const RELEASE_MS = 300;

/// While `active` (and just after), no key does anything in the window.
export function useSwallowKeys(active) {
  useEffect(() => {
    if (!active) return undefined;
    const stop = (e) => { e.preventDefault(); e.stopImmediatePropagation(); };
    for (const type of EVENTS) window.addEventListener(type, stop, true);
    return () => setTimeout(() => { for (const type of EVENTS) window.removeEventListener(type, stop, true); }, RELEASE_MS);
  }, [active]);
}
