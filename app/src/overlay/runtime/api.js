import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ICON_PX } from "@/lib/iconImage";

/// Tauri surface for the overlay window only.
export const api = {
  ready: () => invoke("overlay_ready"),
  close: () => invoke("overlay_close"),
  getSettings: () => invoke("get_settings"),
  getProfile: (id) => invoke("get_overlay_profile", { id }),
  /// The overlay points at profile `id` and gets what each of its items shows (the host's one
  /// processed copy): id → { icon, label, error, bar?, value_text? }, `icon` the processed image in the theme's
  /// ink (the host reads it from the theme: no tint is sent). Again as `overlay-views` events.
  openViews: (id) => invoke("overlay_view_open", { client: "overlay", profile: id, ink: null }),
  /// The processed image for each icon ref (profile and folder icons): { ref: icon }.
  resolveIcons: (refs) => invoke("resolve_icons", { refs, px: ICON_PX }),
  /// Press an item (`trigger`: `press`, `down` or `up`), or turn a dial by `ticks` (signed: positive is
  /// right, a wheel notch away from you). `keepOpen`: don't hand focus back (a dial, which stays open,
  /// or a key's release, whose press already did).
  executeItem: (profileId, itemId, { trigger = null, ticks = null, keepOpen = false } = {}) =>
    invoke("execute_overlay_item", { profileId, itemId, trigger, ticks, keepOpen }),
  warpPointer: (dx, dy) => invoke("overlay_warp_pointer", { dx, dy }),
};

export { listen };
