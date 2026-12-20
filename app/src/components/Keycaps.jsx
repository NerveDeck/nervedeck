// A binding shown as keycaps ("Ctrl + Alt + Space" → three caps), the way the website draws keys.
// Mac modifiers become their glyphs (⌘ ⌥ ⇧ ⌃) so a cap stays small.
import { cn } from "@/lib/utils";

const GLYPH = { "⌘ command": "⌘", "⌥ option": "⌥", "⇧ shift": "⇧", "⌃ control": "⌃" };

/// The caps of a binding label (keys joined by " + ").
export function keyParts(label) {
  return String(label ?? "").split(" + ").map((k) => k.trim()).filter(Boolean)
    .map((k) => GLYPH[k.toLowerCase()] ?? k);
}

/// `label`: a binding label; `keys`: the caps directly. `animate` drops each cap in (recording).
export function Keycaps({ label, keys, className, capClassName, animate = false }) {
  const parts = keys ?? keyParts(label);
  if (!parts.length) return null;
  return (
    <span className={cn("inline-flex min-w-0 items-center gap-[3px]", className)}>
      {parts.map((k, i) => (
        <kbd key={`${i}-${k}`} className={cn("keycap", capClassName)}
          style={animate ? { animation: "key-down 220ms var(--ease-spring) both", animationDelay: `${i * 40}ms` } : undefined}>
          {k}
        </kbd>
      ))}
    </span>
  );
}
