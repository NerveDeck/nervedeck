// The editor's sidebar content: the profiles,
// then the editor's own pages (Themes and Overlay Settings on the overlay, Devices on
// the deck). `+` in the sidebar's toolbar row makes a profile and starts renaming it, so
// typing names it; the chevron beside it (or a right click on `+`) offers Import….
// Row commands live in the right-click menu: Rename, Duplicate, Make Default, Move Up/Down
// (the order is the auto-open priority), Delete… with a confirmation. Double-click or F2
// renames a row in place. Ctrl/⌘ N makes a profile from anywhere in the editor.
import { useEffect, useRef, useState } from "react";
import { AppWindow, ChevronDown, Plus, Settings2, Star } from "lucide-react";
import { ProfileTile } from "@/components/Icon";
import { Keycaps } from "@/components/Keycaps";
import { Button } from "@/components/ui/button";
import { SidebarBody, SidebarCard, SidebarItem, SidebarPortal, SidebarSection, SidebarToolbarPortal } from "@/components/shell";
import { profileColor } from "@/lib/kinds";
import { useConfirm } from "@/components/confirm";
import { useFlip } from "@/hooks/useFlip";
import { showContextMenu } from "@/lib/nativeMenu";
import { strings } from "@/lib/i18n";
import { ruleSummary } from "@/lib/autoOpen";
import { cn } from "@/lib/utils";
import { IS_MAC } from "@/lib/platform";
import { useOverlayEditor } from "./store";
import { keybindLabel } from "./ProfileProperties";
import { useProfileTransfer } from "./ProfileTransfer";
import { KnobLoader } from "@/components/KnobLoader";
import { NativeSelect } from "@/components/ui/native-select";
import { allTags, hasTag, useTagFilter } from "@/deck/config/tags";

/// The app a profile auto-opens for, as row detail.
export function AutoOpenMeta({ profile: p }) {
  const app = ruleSummary(p.auto_open, strings.overlay.rule_area_summary);
  return app ? <span className="flex min-w-0 items-center gap-1 truncate" title={strings.sidebar.opens_for.replace("{app}", app)}><AppWindow className="size-3 shrink-0" /><span className="truncate">{strings.sidebar.opens_for.replace("{app}", app)}</span></span> : null;
}

/// A overlay profile's second line: its keybind as keycaps, else the app it opens for.
const overlayRowMeta = (p) => (p.keybind?.inputs?.length > 0
  ? <Keycaps label={keybindLabel(p.keybind)} className="overflow-hidden" capClassName="h-[18px] min-w-[18px] text-[10px]" />
  : p.auto_open ? <AutoOpenMeta profile={p} /> : null);

const OVERLAY_FOOTER = [["settings", Settings2, () => strings.sidebar.overlay_settings]];

/// The text field a row turns into while it's renamed. Enter or blur keeps the name,
/// Esc puts the old one back; `onDone(committed)` either way.
function RenameField({ initial, onCommit, onDone }) {
  const ref = useRef(null);
  const done = useRef(false);
  useEffect(() => { const el = ref.current; el?.focus(); el?.select(); }, []);
  const finish = (commit) => {
    if (done.current) return;
    done.current = true;
    const v = ref.current?.value.trim();
    if (commit && v && v !== initial) onCommit(v);
    onDone(commit);
  };
  return (
    <input ref={ref} defaultValue={initial} aria-label={strings.sidebar.rename_label} spellCheck={false}
      onClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") { e.preventDefault(); finish(true); }
        else if (e.key === "Escape") { e.preventDefault(); finish(false); }
      }}
      onBlur={() => finish(true)}
      className="h-7 w-full min-w-0 rounded-md border border-ring bg-field px-1.5 text-[15px] font-semibold outline-none ring-[3px] ring-ring/25" />
  );
}

/// `footer`: `[page id, icon, label()]` rows that swap the main area, in a
/// section titled `sectionTitle`. `deck`: the deck's list: no default profile (each device has
/// its own), and a tag filter on top.
export function ProfileList({ page, onPage, footer = OVERLAY_FOOTER, rowMeta = overlayRowMeta, sectionTitle = strings.sidebar.section_overlay, deck = false }) {
  const { index, profile, openProfile, saveIndex, addProfile, duplicateProfile, deleteProfile, commit } = useOverlayEditor();
  const confirm = useConfirm();
  const t = strings.overlay;
  const s = strings.sidebar;
  const [tagChoice, setTagChoice] = useTagFilter();
  // The open profile as edited (the index follows once saved): its row, and the tags in use.
  const lives = (index?.profiles ?? []).map((p) => (p.id === profile?.id
    ? { ...p, name: profile.name, icon: profile.icon, keybind: profile.keybind, auto_open: profile.auto_open, tags: profile.tags ?? [] } : p));
  const tags = deck ? allTags(lives) : [];
  // A tag nobody has any more filters nothing. The open profile stays listed while it is edited.
  const activeTag = tags.find((t) => t === tagChoice) ?? null;
  const profiles = lives.filter((p) => !activeTag || p.id === profile?.id || hasTag(p, activeTag));
  const flipRef = useFlip(profiles.map((p) => p.id));
  const transfer = useProfileTransfer();
  // The row being renamed, and the row that just arrived (it flashes once).
  const [renaming, setRenaming] = useState(null);
  const [fresh, setFresh] = useState(null);

  const startRename = (id) => setRenaming(id);
  const newProfile = async () => {
    onPage("editor");
    // Made while filtering: it gets that tag, or it would vanish from the list.
    const id = await addProfile(t.new_profile_name, activeTag ? { tags: [activeTag] } : undefined);
    if (id) { setFresh(id); setRenaming(id); }
  };
  const duplicate = async (p) => {
    onPage("editor");
    const id = await duplicateProfile(p.id, t.copy_suffix);
    if (id) { setFresh(id); setRenaming(id); }
  };
  const importMenu = (e) => showContextMenu([
    { text: s.new_profile, action: newProfile },
    { text: strings.profileTransfer.import, enabled: !transfer.busy, action: transfer.importFile },
  ], e);
  // Names are edited on the open profile (the list's rows follow the saved index).
  const rename = (id, name) => { if (profile?.id === id) commit((p) => { p.name = name; }); };
  // After naming a new profile, the next thing is filling it: go to the palette's search.
  const renamed = (id, committed) => {
    setRenaming(null);
    if (id === fresh) setFresh(null);
    if (committed && id === fresh) requestAnimationFrame(() => document.querySelector("[data-palette] input")?.focus());
  };

  const newRef = useRef(newProfile);
  newRef.current = newProfile;
  useEffect(() => {
    const onKey = (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "n") return;
      e.preventDefault();
      newRef.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const open = (p) => { onPage("editor"); if (p.id !== profile?.id) openProfile(p.id); };
  const openAndRename = async (p) => {
    onPage("editor");
    if (p.id !== profile?.id) await openProfile(p.id);
    startRename(p.id);
  };
  // Moves past the neighbour on screen (a filtered-out profile is not one).
  const move = (id, by) => saveIndex((i) => {
    const shown = profiles.map((p) => p.id);
    const other = shown[shown.indexOf(id) + by];
    const from = i.profiles.findIndex((p) => p.id === id);
    const to = i.profiles.findIndex((p) => p.id === other);
    if (from >= 0 && to >= 0) i.profiles.splice(to, 0, ...i.profiles.splice(from, 1));
  });
  const askDelete = async (p) => {
    const ok = await confirm({
      title: s.delete_confirm_title.replace("{name}", p.name || strings.common.unnamed),
      message: s.delete_confirm_body,
      confirmLabel: s.delete_confirm,
      destructive: true,
    });
    if (ok) deleteProfile(p.id);
  };
  const menuFor = (p, i) => [
    { text: s.rename, action: () => openAndRename(p) },
    { text: t.duplicate, action: () => duplicate(p) },
    ...(deck ? [] : [{ text: s.make_default, enabled: p.id !== index?.default_profile, action: () => saveIndex((x) => { x.default_profile = p.id; }) }]),
    "-",
    { text: strings.common.move_up, enabled: i > 0, action: () => move(p.id, -1) },
    { text: strings.common.move_down, enabled: i < profiles.length - 1, action: () => move(p.id, 1) },
    "-",
    { text: s.delete_profile, enabled: (index?.profiles?.length ?? 0) > 1, action: () => askDelete(p) },
  ];

  return (
    <>
    <SidebarToolbarPortal>
      <div className="flex items-center rounded-lg">
        <Button variant="ghost" size="icon" className="rounded-r-none" title={`${s.new_profile} (${IS_MAC ? "⌘" : "Ctrl+"}N)`} aria-label={s.new_profile}
          disabled={transfer.busy === "import"} onClick={newProfile} onContextMenu={importMenu}>
          {transfer.busy === "import" ? <KnobLoader size={16} /> : <Plus />}
        </Button>
        <Button variant="ghost" size="icon" className="w-5 rounded-l-none text-muted-foreground [&_svg]:size-3" title={s.more_new} aria-label={s.more_new}
          aria-haspopup="menu" disabled={!!transfer.busy} onClick={importMenu}>
          <ChevronDown />
        </Button>
      </div>
    </SidebarToolbarPortal>
    <SidebarPortal>
      <SidebarBody>
        {deck && (
          <SidebarSection>
            <NativeSelect aria-label={s.tag_filter_label} title={s.tag_filter_label} wrapperClassName="w-full" value={activeTag ?? ""}
              disabled={tags.length === 0} onValueChange={(v) => setTagChoice(v || null)}>
              <option value="">{s.tag_filter_all}</option>
              {tags.map((t) => <option key={t} value={t}>{t}</option>)}
            </NativeSelect>
          </SidebarSection>
        )}
        <SidebarSection title={s.section_profiles}>
          <div className="flex flex-col gap-1">
          {profiles.map((p, i) => {
            const live = p;
            const active = p.id === profile?.id && page === "editor";
            const isDefault = !deck && p.id === index?.default_profile;
            const meta = rowMeta(live);
            return (
              <div key={p.id} ref={flipRef(p.id)} className={cn("rounded-xl", p.id === fresh && "animate-flash")}>
                <SidebarCard
                  selected={active}
                  color={profileColor(live)}
                  onClick={() => open(p)}
                  onDoubleClick={() => openAndRename(p)}
                  onKeyDown={(e) => { if (e.key === "F2") { e.preventDefault(); openAndRename(p); } }}
                  onContextMenu={(e) => showContextMenu(menuFor(p, i), e)}
                  tile={<ProfileTile profile={live} className="size-10 rounded-[10px] transition-transform duration-300 ease-[var(--ease-out)] group-hover/card:-rotate-6" iconClassName="size-5" />}
                  title={renaming === p.id
                    ? <RenameField initial={live.name || ""} onCommit={(v) => rename(p.id, v)} onDone={(c) => renamed(p.id, c)} />
                    : (live.name || strings.common.unnamed)}
                  subtitle={renaming === p.id ? null : (meta ?? <span className="text-muted-foreground/70">{s.no_shortcut}</span>)}
                  trailing={isDefault ? <Star title={s.default_tag} aria-label={s.default_tag} className="size-3.5 fill-[var(--kind-orange)] text-[var(--kind-orange)]" /> : null}
                />
              </div>
            );
          })}
          </div>
        </SidebarSection>

        {footer.length > 0 && (
          <SidebarSection title={sectionTitle}>
            {footer.map(([id, Glyph, label]) => (
              <SidebarItem key={id} selected={page === id} onClick={() => onPage(id)}
                icon={<Glyph />} title={label()} />
            ))}
          </SidebarSection>
        )}
      </SidebarBody>
    </SidebarPortal>
    </>
  );
}
