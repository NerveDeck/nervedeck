import { forwardRef } from "react";
import { useIconUri } from "@/hooks/useIconUri";
import { useIconBackdrop } from "@/hooks/useIconBackdrop";
import { cn } from "@/lib/utils";
import { isCustomIcon } from "@/lib/icons";
import { profileColor } from "@/lib/kinds";

/// A custom image file or a runtime data URI (not a Lucide glyph).
const isImageIcon = (value) => isCustomIcon(value) || (typeof value === "string" && value.startsWith("data:"));

/// Renders an icon value (Lucide name, custom image or runtime data URI).
/// With no resolvable icon it shows `fallback` (e.g. a monogram), or nothing.
export function Icon({ value, className = "size-6", fallback = null, alt = "" }) {
  const uri = useIconUri(value);
  if (!uri) return fallback;
  // Lucide is a bare glyph, so it sits inside the box; images (custom files, plugin
  // logos, data URIs) carry their own background and fill it, so the container's shape crops them.
  const image = isImageIcon(value);
  return <img src={uri} alt={alt} draggable={false} className={image ? cn(className, "object-cover p-0") : cn("object-contain", className)} />;
}

/// An icon in a tile (round or rounded-square `className` box). Glyphs sit in
/// the middle at `glyphClassName`; image icons with their own background
/// either paint the tile in their border colour or fill and get cropped by it,
/// so a square icon never shows as a square inside a circle (lib/iconBackdrop.js).
export const IconWell = forwardRef(function IconWell({ value, className, glyphClassName = "size-6", fallback = null, style, ...props }, ref) {
  const uri = useIconUri(value);
  const image = !!uri && isImageIcon(value);
  const { mode, fill } = useIconBackdrop(image ? uri : null);
  return (
    <span ref={ref} className={cn("flex items-center justify-center overflow-hidden", className)}
      style={mode === "fill" ? { ...style, background: fill } : style} {...props}>
      {!uri ? fallback
        : !image ? <img src={uri} alt="" draggable={false} className={cn("object-contain", glyphClassName)} />
        : mode === "cover" ? <img src={uri} alt="" draggable={false} className="size-full object-cover" />
        : <img src={uri} alt="" draggable={false} className="size-[71%] object-contain" />}
    </span>
  );
});

/// An icon in the current text colour, so a coloured tile can carry it: Lucide glyphs
/// are drawn as a mask over `currentColor`; images (logos, custom files) stay as they are.
export function InkIcon({ value, className = "size-4", fallback = null }) {
  const uri = useIconUri(value);
  if (!uri) return fallback;
  if (isImageIcon(value)) return <img src={uri} alt="" draggable={false} className={cn("rounded-[3px] object-cover", className)} />;
  const mask = `url(${JSON.stringify(uri)}) center / contain no-repeat`;
  return <span aria-hidden className={cn("inline-block shrink-0 bg-current", className)} style={{ WebkitMask: mask, mask }} />;
}

/// A profile's badge: its icon in white on a tile of the profile's colour (lib/kinds.js).
export function ProfileTile({ profile, className, iconClassName = "size-[14px]" }) {
  const c = profileColor(profile);
  return (
    <span aria-hidden
      className={cn("flex size-6 shrink-0 items-center justify-center rounded-[7px] text-white shadow-[inset_0_1px_0_rgb(255_255_255/0.25),0_1px_2px_rgb(0_0_0/0.18)]", className)}
      style={{ background: `linear-gradient(180deg, color-mix(in oklab, ${c} 78%, white), ${c})` }}>
      <InkIcon value={profile?.icon} className={iconClassName}
        fallback={<span className="text-[11px] font-bold leading-none">{(profile?.name || "?").trim().slice(0, 1).toUpperCase()}</span>} />
    </span>
  );
}

/// Stable OKLCH hue for `name`, kept in the green → aqua arc (140–200)
/// so monograms sit with the mint and aqua palette.
export function monogramHue(name) {
  return 140 + [...(name || "")].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 61, 0);
}

/// First letter of `name` in a tile tinted per name; the fallback for unnamed icons.
export function Monogram({ name, className }) {
  const hue = monogramHue(name);
  return (
    <span
      className={cn("flex items-center justify-center rounded-md text-xs font-semibold", className)}
      style={{ background: `oklch(0.34 0.07 ${hue})`, color: `oklch(0.9 0.07 ${hue})` }}
    >
      {(name || "?").trim().slice(0, 1).toUpperCase()}
    </span>
  );
}
