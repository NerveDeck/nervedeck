// The open profile's settings behind the profile bar's settings button: name, icon,
// auto-open rule and delete, plus what the `fields` the editor asks for don't already
// show in the bar itself (ProfileBar).
import { Button } from "@/components/ui/button";
import { NativeSelect } from "@/components/ui/native-select";
import { useConfirm } from "@/components/confirm";
import { strings } from "@/lib/i18n";
import { modifierName } from "@/lib/platform";
import { AutoOpenRules } from "./AutoOpenRules";
import { BigIconTile } from "./ItemConfig";
import { ButtonGroup, FIELD, FormSection, Hero, SwitchRow } from "./form";
import { profileColor } from "@/lib/kinds";
import { Keycaps } from "@/components/Keycaps";
import { useOverlayEditor } from "./store";
import { useOptionalConfigStore } from "@/config/store";
import { TagsField } from "@/deck/config/TagsField";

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

export function ProfileProperties({ fields }) {
  const { profile, commit, index, deleteProfile } = useOverlayEditor();
  const confirm = useConfirm();
  // "AI assistants" belongs to Settings → Automation: shown when that is (or the profile is already on).
  const { developerMode, controlApi } = useOptionalConfigStore() ?? {};
  const t = strings.overlay;
  const onlyProfile = (index?.profiles?.length ?? 0) <= 1;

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
        chips={profile.keybind?.inputs?.length > 0 && <span className="inline-flex h-6 items-center rounded-full bg-card px-1.5 shadow-soft ring-1 ring-border"><Keycaps label={keybindLabel(profile.keybind)} capClassName="h-[18px] min-w-[18px] text-[10px]" /></span>} />
      {fields.tags && <TagsField />}

      <AutoOpenRules title={t.auto_open_deck} rule={profile.auto_open}
        onChange={(rule) => commit((p) => { p.auto_open = rule; })} />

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
