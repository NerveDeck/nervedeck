// The open profile's settings behind the profile bar's settings button: name, icon,
// auto-open rule and delete, plus what the `fields` the editor asks for don't already
// show in the bar itself (ProfileBar).
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { NativeSelect } from "@/components/ui/native-select";
import { Slider } from "@/components/ui/slider";
import { SettingsRow } from "@/components/app-ui";
import { useConfirm } from "@/components/confirm";
import { api } from "@/lib/tauri";
import { strings } from "@/lib/i18n";
import { modifierName } from "@/lib/platform";
import { cn } from "@/lib/utils";
import { AutoOpenRules } from "./AutoOpenRules";
import { BigIconTile } from "./ItemConfig";
import { ButtonGroup, Chip, FIELD, FormSection, Hero, Row, SwitchRow } from "./form";
import { Star } from "lucide-react";
import { Keycaps } from "@/components/Keycaps";
import { profileColor } from "@/lib/kinds";
import { useOverlayEditor } from "./store";
import { useOptionalConfigStore } from "@/config/store";
import { TagsField } from "@/deck/config/TagsField";
import { userError, isCancelled } from "@/lib/userError";

/// A choice over `[value, label]` options: two options are a button group,
/// more are a pop-up.
export function PopupChoice({ value, onChange, options, disabled, label }) {
  if (options.length === 2) return <ButtonGroup value={value} onChange={onChange} options={options} disabled={disabled} label={label} />;
  return (
    <NativeSelect aria-label={label} wrapperClassName={FIELD} value={value} onValueChange={onChange} disabled={disabled}>
      {options.map(([v, text]) => <option key={v} value={v}>{text}</option>)}
    </NativeSelect>
  );
}

export { ButtonGroup };

export const TRIGGER_KEYS = [
  ["Space", 0x20], ["Enter", 0x0D], ["Tab", 0x09], ["Backspace", 0x08], ["Esc", 0x1B],
  ["Insert", 0x2D], ["Delete", 0x2E], ["Home", 0x24], ["End", 0x23], ["Page Up", 0x21], ["Page Down", 0x22],
  ["Left", 0x25], ["Right", 0x27], ["Up", 0x26], ["Down", 0x28],
  ...Array.from({ length: 26 }, (_, i) => [String.fromCharCode(65 + i), 0x41 + i]),
  ...Array.from({ length: 10 }, (_, i) => [String(i), 0x30 + i]),
  ...Array.from({ length: 12 }, (_, i) => [`F${i + 1}`, 0x70 + i]),
];

/// Trigger recorder: a button that
/// records the next combo — keys, mouse buttons, macro keys, knobs, vendor HID
/// buttons — through the backend's low-level watcher. While recording, Clear
/// stops listening and removes the keybind.
function useBindingRecorder({ onChange, onClear }) {
  const [recording, setRecording] = useState(false);
  const [error, setError] = useState("");
  const record = async () => {
    if (recording) return;
    setRecording(true);
    setError("");
    try {
      onChange?.(JSON.parse(await api.captureBinding()));
    } catch (e) {
      if (!isCancelled(e)) setError(userError(e));
    } finally {
      setRecording(false);
    }
  };
  const clear = () => {
    onClear?.();
    api.cancelCaptureBinding?.().catch(() => {});
  };
  return { recording, error, record, clear };
}

function RecorderButtons({ label, recording, record, clear, onClear, className }) {
  return (
    <div className={cn("flex min-w-0 items-center gap-1.5", className)}>
      <Button variant="outline" size="sm" onClick={record} title={strings.topBar.keybind_tooltip}
        className={cn("min-w-0 flex-1 justify-center", recording && "border-destructive/50 bg-destructive/5 ring-[3px] ring-destructive/15")}>
        {recording ? (
          <span className="flex min-w-0 items-center gap-2 truncate text-destructive">
            <span aria-hidden className="size-2 shrink-0 rounded-full bg-destructive [animation:pulse-dot_1s_ease-in-out_infinite]" />
            {strings.topBar.recording_short}
          </span>
        ) : label ? (
          <Keycaps label={label} animate className="overflow-hidden" />
        ) : (
          <span className="truncate text-muted-foreground">{strings.topBar.keybind_placeholder}</span>
        )}
      </Button>
      {recording && onClear && (
        <Button variant="destructive" size="sm" title={strings.overlay.clear_keybind} onClick={clear}>{strings.common.clear}</Button>
      )}
    </div>
  );
}

/// Display text of a keybind: its recorded label, else one built from the input ids.
export function keybindLabel(keybind) {
  if (keybind?.label) return keybind.label;
  return (keybind?.inputs ?? []).map((id) => {
    const [dev, code] = [id.slice(0, 1), id.slice(2)];
    if (dev === "k") return modifierName(Number(code)) ?? TRIGGER_KEYS.find(([, c]) => c === Number(code))?.[0] ?? `Key ${code}`;
    if (dev === "m") return `Mouse ${code}`;
    return code;
  }).join(" + ");
}

/// Keybind recorder plus the Press to open / Hold button group. `keybind` is
/// `{ inputs, mode, label }` or null. With a `label` it renders as form rows
/// (inside a FormSection); without, as a stacked block for settings pages.
/// `settings`: as two rows of a Settings group (the binding, then Toggle/Hold, greyed out
/// until a binding is set). Else `label` gives two inspector rows, and
/// without one the controls stack. `compact`: the recorder alone, for a one-line bar.
export function KeybindField({ keybind, onChange, label, hint, settings = false, compact = false }) {
  const t = strings.overlay;
  const rec = useBindingRecorder({
    onChange: (b) => onChange({ ...b, mode: keybind?.mode ?? "toggle" }),
    onClear: () => onChange(null),
  });
  const shown = keybind ? keybindLabel(keybind) : "";
  const buttons = <RecorderButtons label={shown} {...rec} onClear={() => onChange(null)} className={label ? "w-full max-w-56" : undefined} />;
  if (compact) {
    return (
      <>
        <RecorderButtons label={shown} {...rec} onClear={() => onChange(null)} className="w-36" />
        {rec.error && <span className="max-w-40 truncate text-xs text-destructive" title={rec.error}>{rec.error}</span>}
      </>
    );
  }
  if (settings) {
    return (
      <>
        <SettingsRow label={label} hint={rec.error ? <span className="text-destructive">{rec.error}</span> : hint} controlClassName="w-56 shrink-0 justify-end">
          {buttons}
        </SettingsRow>
        <SettingsRow label={t.trigger_mode}>
          <ButtonGroup label={t.trigger_mode} value={keybind?.mode === "hold" ? "hold" : "toggle"} disabled={!keybind}
            onChange={(m) => keybind && onChange({ ...keybind, mode: m })}
            options={[["toggle", t.trigger_toggle], ["hold", t.trigger_hold]]} />
        </SettingsRow>
      </>
    );
  }
  const mode = keybind && (
    <ButtonGroup label={t.trigger_mode} value={keybind.mode === "hold" ? "hold" : "toggle"} onChange={(m) => onChange({ ...keybind, mode: m })}
      options={[["toggle", t.trigger_toggle], ["hold", t.trigger_hold]]} className={label ? undefined : "w-full"} />
  );
  const error = rec.error ? <p className="text-xs text-destructive">{rec.error}</p> : null;

  if (label) {
    return (
      <>
        <Row label={label} hint={hint}>{buttons}</Row>
        {mode && <Row label={t.trigger_mode}>{mode}</Row>}
        {error}
      </>
    );
  }
  return (
    <div className="flex flex-col gap-2">
      {buttons}
      {mode}
      {error}
    </div>
  );
}

export const OVERLAY_FIELDS = { makeDefault: true, keybind: true, placement: true, anchored: true, hoverMode: true, openAction: true, assistant: true };

export function ProfileProperties({ fields = OVERLAY_FIELDS }) {
  const { model, profile, commit, index, saveIndex, deleteProfile } = useOverlayEditor();
  const confirm = useConfirm();
  // "AI assistants" belongs to Settings → Automation: shown when that is (or the profile is already on).
  const { developerMode, controlApi } = useOptionalConfigStore() ?? {};
  const t = strings.overlay;
  const w = strings.wheelEditor;
  const fixed = profile.placement?.mode === "fixed";
  const isDefault = index?.default_profile === profile.id;
  const onlyProfile = (index?.profiles?.length ?? 0) <= 1;
  // Open the action directly: only offered while the profile holds just that one action.
  const canOpenAction = !!model.soleAction?.(profile);
  const openActionHint = model.itemsKey === "items"
    ? (canOpenAction ? t.open_action_hint : t.open_action_off)
    : (canOpenAction ? t.open_action_deck_hint : t.open_action_deck_off);

  const askDelete = async () => {
    const s = strings.sidebar;
    const ok = await confirm({
      title: s.delete_confirm_title.replace("{name}", profile.name || strings.common.unnamed),
      message: s.delete_confirm_body,
      confirmLabel: s.delete_confirm,
      destructive: true,
    });
    if (ok) deleteProfile(profile.id);
  };

  return (
    <div className="flex flex-col gap-4">
      <Hero color={profileColor(profile)}
        icons={<BigIconTile value={profile.icon} onChange={(v) => commit((p) => { p.icon = v; })} contextKey={`overlay-profile:${profile.id}:icon`} color={profileColor(profile)} />}
        title={profile.name} onTitle={(v) => commit((p) => { p.name = v; })} titleLabel={strings.sliceConfig.title_label}
        placeholder={strings.common.unnamed}
        chips={(
          <>
            {fields.makeDefault && isDefault && <Chip icon={Star} color="var(--kind-orange)">{strings.sidebar.default_tag}</Chip>}
            {profile.keybind?.inputs?.length > 0 && <span className="inline-flex h-6 items-center rounded-full bg-card px-1.5 shadow-soft ring-1 ring-border"><Keycaps label={keybindLabel(profile.keybind)} capClassName="h-[18px] min-w-[18px] text-[10px]" /></span>}
          </>
        )} />
      {fields.tags && <TagsField />}

      {fields.keybind && profile.keybind && (
        <FormSection>
          <Row label={t.trigger_mode}>
            <ButtonGroup label={t.trigger_mode} value={profile.keybind.mode === "hold" ? "hold" : "toggle"}
              onChange={(m) => commit((p) => { p.keybind.mode = m; })}
              options={[["toggle", t.trigger_toggle], ["hold", t.trigger_hold]]} />
          </Row>
        </FormSection>
      )}

      <AutoOpenRules title={fields.keybind ? t.auto_open : t.auto_open_deck} rule={profile.auto_open} screenArea={!!fields.placement}
        onChange={(rule) => commit((p) => { p.auto_open = rule; })} />

      {(fields.makeDefault || fields.placement) && (
        <FormSection>
          {fields.makeDefault && (
            <SwitchRow label={t.set_default} checked={isDefault} disabled={isDefault}
              onCheckedChange={(v) => { if (v) saveIndex((i) => { i.default_profile = profile.id; }); }} />
          )}
          {fields.placement && (
            <Row label={t.placement}>
              <ButtonGroup label={t.placement} value={fixed ? "fixed" : "cursor"}
                onChange={(mode) => commit((p) => { p.placement = mode === "fixed" ? { mode, x: p.placement?.x ?? 0.5, y: p.placement?.y ?? 0.5 } : { mode }; })}
                options={[["cursor", t.placement_cursor], ["fixed", t.placement_fixed]]} />
            </Row>
          )}
        </FormSection>
      )}

      {fields.placement && fixed && (
        <FormSection title={t.placement_position}>
          {["x", "y"].map((axis) => {
            const pct = Math.round((profile.placement[axis] ?? 0.5) * 100);
            return (
              <Row key={axis} label={axis.toUpperCase()}>
                <Slider className="max-w-56" min={0} max={100} step={1} value={[pct]}
                  onValueChange={([v]) => commit((p) => { p.placement[axis] = v / 100; })} aria-label={`${t.placement} ${axis}`} />
                <span className="w-9 shrink-0 text-right text-xs tabular-nums text-muted-foreground">{pct}%</span>
              </Row>
            );
          })}
        </FormSection>
      )}

      {(fields.anchored || fields.hoverMode || fields.openAction) && (
        <FormSection title={w.behavior_label}>
          {fields.anchored && <SwitchRow label={t.anchored} hint={t.anchored_hint} checked={!!profile.anchored} onCheckedChange={(v) => commit((p) => { p.anchored = v; })} />}
          {fields.hoverMode && <SwitchRow label={t.hover_mode} hint={t.hover_mode_hint} checked={!!profile.hover_mode} onCheckedChange={(v) => commit((p) => { p.hover_mode = v; })} />}
          {fields.openAction && <SwitchRow label={t.open_action} hint={openActionHint} disabled={!canOpenAction}
            checked={canOpenAction && !!profile.open_action} onCheckedChange={(v) => commit((p) => { p.open_action = v; })} />}
        </FormSection>
      )}

      {fields.assistant && (developerMode || controlApi || profile.assistant) && (
        <FormSection>
          <SwitchRow label={t.assistant_access} hint={t.assistant_access_hint} checked={!!profile.assistant}
            onCheckedChange={(v) => commit((p) => { p.assistant = v; })} />
        </FormSection>
      )}

      <div className="flex justify-end">
          <Button variant="ghost" size="sm" className="text-destructive hover:bg-destructive/10 hover:text-destructive" disabled={onlyProfile}
            title={onlyProfile ? t.last_profile : undefined} onClick={askDelete}>
            {strings.sidebar.delete_profile}
          </Button>
      </div>
    </div>
  );
}
