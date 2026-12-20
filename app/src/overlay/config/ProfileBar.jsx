// The open profile's settings in the canvas's bar, reachable whatever is selected: the ones used
// while editing in place (layout, Show titles, shortcut), the rest (ProfileProperties, with Default
// and Placement) in a pop-over behind the settings button. The bar is one row at the design size.
import { Settings2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Switch } from "@/components/ui/switch";
import { LayoutSelect } from "@/deck/config/TagsField";
import { strings } from "@/lib/i18n";
import { InfoLabel } from "./form";
import { KeybindField, OVERLAY_FIELDS, ProfileProperties } from "./ProfileProperties";
import { useOverlayEditor } from "./store";

function BarItem({ label, hint, children }) {
  return (
    <div className="flex min-w-0 items-center gap-1.5">
      <InfoLabel title={label} hint={hint} />
      {children}
    </div>
  );
}

/// `fields`: as `ProfileProperties`.
export function ProfileBar({ fields = OVERLAY_FIELDS }) {
  const { profile, commit } = useOverlayEditor();
  if (!profile) return null;
  const t = strings.overlay;

  return (
    <div className="flex shrink-0 flex-nowrap items-center justify-end gap-x-4 text-sm">
      {fields.tags && <BarItem label={strings.deck.profile_type_label}><LayoutSelect /></BarItem>}
      {fields.showLabels && (
        <BarItem label={strings.settings.show_labels}>
          <Switch aria-label={strings.settings.show_labels} checked={!!profile.show_labels} onCheckedChange={(v) => commit((p) => { p.show_labels = !!v; })} />
        </BarItem>
      )}
      {fields.keybind && (
        <BarItem label={strings.topBar.keybind_label} hint={t.profile_keybind_hint}>
          {/* Keyed: a recording's error belongs to the profile it was made on. */}
          <KeybindField key={profile.id} compact keybind={profile.keybind} onChange={(kb) => commit((p) => { p.keybind = kb; })} />
        </BarItem>
      )}
      <Popover key={profile.id}>
        <PopoverTrigger asChild>
          <Button variant="outline" size="icon" className="size-8" title={t.profile_settings} aria-label={t.profile_settings}>
            <Settings2 />
          </Button>
        </PopoverTrigger>
        <PopoverContent align="end" collisionPadding={12}
          className="max-h-(--radix-popover-content-available-height) w-[380px] overflow-y-auto rounded-xl bg-background p-3 scroll-thin">
          <ProfileProperties fields={fields} />
        </PopoverContent>
      </Popover>
    </div>
  );
}
