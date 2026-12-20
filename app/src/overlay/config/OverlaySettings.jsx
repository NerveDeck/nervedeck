// Overlay settings (shown in the Overlay view): Kando's input tuning. Themes have their own
// top-level view (config/ThemesView). Everything lives in settings.json under `overlay`; the overlay window
// applies it live.
import { useEffect, useState } from "react";
import { Slider } from "@/components/ui/slider";
import { Switch } from "@/components/ui/switch";
import { NativeSelect } from "@/components/ui/native-select";
import { SettingsGroup, SettingsRow } from "@/components/app-ui";
import { strings } from "@/lib/i18n";
import { IS_LINUX, IS_WINDOWS } from "@/lib/platform";
import { DEFAULT_MENU_SETTINGS } from "../runtime/menu";

function RangeRow({ label, hint, min, max, value, onCommit }) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  return (
    <SettingsRow label={label} hint={hint} controlClassName="flex w-60 shrink-0 items-center gap-3">
      <Slider min={min} max={max} step={5} value={[v]} aria-label={label} onValueChange={([n]) => setV(n)} onValueCommit={([n]) => onCommit(n)} />
      <span className="w-12 text-right text-xs tabular-nums text-muted-foreground">{v} px</span>
    </SettingsRow>
  );
}

/// The Overlay settings page. `value` is `settings.overlay`.
export function OverlaySettings({ value, onChange }) {
  const overlay = value ?? {};
  const t = strings.overlay;
  const set = (patch) => onChange({ ...overlay, ...patch });
  // stealFocus/hideOnFocusOut are read by the backend (engine.rs), not the menu.
  const tuning = { ...DEFAULT_MENU_SETTINGS, hideOnFocusOut: true, numberKeys: true, showKeyHints: true, ...overlay };
  const toggle = (k, label, hint, disabled = false) => (
    <SettingsRow key={k} label={label} hint={hint} htmlFor={`overlay-${k}`}>
      <Switch id={`overlay-${k}`} disabled={disabled} checked={!!tuning[k]} onCheckedChange={(v) => set({ [k]: !!v })} />
    </SettingsRow>
  );

  // `stealFocus`: true (always), false (never) or "fullscreen". Unset: always on Windows, full
  // screen only on Linux, never on macOS where the overlay is a non-activating panel (engine.rs).
  const focusMode = overlay.stealFocus === true ? "always"
    : overlay.stealFocus === false ? "none"
    : overlay.stealFocus === "fullscreen" ? "fullscreen"
    : IS_WINDOWS ? "always" : IS_LINUX ? "fullscreen" : "none";
  const setFocusMode = (m) => set({ stealFocus: m === "always" ? true : m === "none" ? false : "fullscreen" });

  return (
    <>
    <SettingsGroup title={t.input_title} description={t.input_hint}>
      {toggle("enableMarkingMode", t.marking_mode, t.marking_mode_hint)}
      {toggle("hoverModeNeedsConfirmation", t.hover_confirm, t.hover_confirm_hint)}
      {toggle("rmbSelectsParent", t.right_click_back, t.right_click_back_hint)}
      {toggle("warpMouse", t.warp_pointer, t.warp_pointer_hint)}
      <SettingsRow label={t.steal_focus} hint={t.steal_focus_hint} htmlFor="overlay-stealFocus">
        <NativeSelect id="overlay-stealFocus" value={focusMode} onValueChange={setFocusMode}>
          <option value="none">{t.focus_none}</option>
          <option value="always">{t.focus_always}</option>
          <option value="fullscreen">{t.focus_fullscreen}</option>
        </NativeSelect>
      </SettingsRow>
      {toggle("hideOnFocusOut", t.hide_on_focus_out, focusMode === "none" ? t.hide_on_focus_out_off : t.hide_on_focus_out_hint, focusMode === "none")}
      <RangeRow label={t.dead_zone} hint={t.dead_zone_hint} min={0} max={150} value={tuning.centerDeadZone} onCommit={(v) => set({ centerDeadZone: v })} />
      <RangeRow label={t.parent_distance} hint={t.parent_distance_hint} min={50} max={300} value={tuning.minParentDistance} onCommit={(v) => set({ minParentDistance: v })} />
    </SettingsGroup>
    <SettingsGroup title={t.keys_title} description={IS_LINUX ? t.keys_hint_linux : t.keys_hint}>
      {toggle("numberKeys", t.number_keys, t.number_keys_hint)}
      {toggle("showKeyHints", t.show_key_hints, t.show_key_hints_hint)}
    </SettingsGroup>
    </>
  );
}
