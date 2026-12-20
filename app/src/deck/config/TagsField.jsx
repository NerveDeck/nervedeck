// The Tags section of a deck profile's properties: its tags as chips (× takes one off) and an
// Add Tag pop-over listing the tags other profiles have, with a field to make a new one.
import { useState } from "react";
import { Plus, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { useOverlayEditor } from "@/overlay/config/store";
import { FormSection } from "@/overlay/config/form";
import { strings } from "@/lib/i18n";
import { NativeSelect } from "@/components/ui/native-select";
import { useProfileTypes } from "@/lib/profileTypes";
import { MAX_TAG_LENGTH, allTags, cleanTag, hasTag, profileType } from "./tags";

/// The profile's layout (its type): a pop-up when there is a choice, else its name.
export function LayoutSelect() {
  const { profile, commit } = useOverlayEditor();
  const d = strings.deck;
  // The deck types the host provides: a profile's type decides which kinds it holds (an item the
  // type doesn't support stays in the file, shown disabled, so changing the type loses nothing).
  const deckTypes = useProfileTypes().filter((t) => t.surface === "deck");
  if (deckTypes.length <= 1) return <span className="text-sm text-muted-foreground">{d.profile_types[profileType(profile)] ?? profileType(profile)}</span>;
  return (
    <NativeSelect aria-label={d.profile_type_label} value={profileType(profile)}
      onChange={(e) => commit((p) => { p.type = e.target.value; })}>
      {deckTypes.map((t) => <option key={t.id} value={t.id}>{d.profile_types[t.id] ?? t.label}</option>)}
      {!deckTypes.some((t) => t.id === profileType(profile)) && <option value={profileType(profile)}>{profileType(profile)}</option>}
    </NativeSelect>
  );
}

export function TagsField() {
  const { profile, index, commit } = useOverlayEditor();
  const d = strings.deck;
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const tags = profile.tags ?? [];
  const known = allTags([...(index?.profiles ?? []), profile]);
  const free = known.filter((t) => !hasTag(profile, t));

  const add = (raw) => {
    const typed = cleanTag(raw);
    if (!typed) return;
    // Typing a tag that exists in another spelling attaches that one.
    const tag = known.find((t) => t.toLowerCase() === typed.toLowerCase()) ?? typed;
    if (!hasTag(profile, tag)) commit((p) => { p.tags = [...(p.tags ?? []), tag]; });
    setText("");
    setOpen(false);
  };
  const remove = (tag) => commit((p) => { p.tags = (p.tags ?? []).filter((t) => t !== tag); });

  return (
    <FormSection title={d.tags_title}>
      <div className="flex flex-col gap-2">
        <div className="flex flex-wrap items-center gap-1.5">
          {tags.map((t) => (
            <span key={t} className="inline-flex h-6 max-w-full items-center gap-1 rounded-md bg-muted pl-2 pr-0.5 text-xs font-medium ring-1 ring-border">
              <span className="truncate">{t}</span>
              <button type="button" aria-label={d.tag_remove.replace("{tag}", t)} title={d.tag_remove.replace("{tag}", t)} onClick={() => remove(t)}
                className="flex size-5 items-center justify-center rounded text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring">
                <X className="size-3" />
              </button>
            </span>
          ))}
          <Popover open={open} onOpenChange={(o) => { setOpen(o); if (!o) setText(""); }}>
            <PopoverTrigger asChild>
              <Button variant="ghost" size="sm" className="h-6 gap-1 px-2 text-xs"><Plus className="size-3.5" /> {d.tag_add}</Button>
            </PopoverTrigger>
            <PopoverContent align="start" className="flex w-60 flex-col gap-2 p-2">
              {free.length > 0 && (
                <div className="flex max-h-40 flex-col overflow-y-auto">
                  <span className="px-2 py-1 text-xs font-medium text-muted-foreground">{d.tag_existing}</span>
                  {free.map((t) => (
                    <button key={t} type="button" onClick={() => add(t)}
                      className="truncate rounded-md px-2 py-1.5 text-left text-sm outline-none hover:bg-accent focus-visible:bg-accent">{t}</button>
                  ))}
                </div>
              )}
              <form className="flex gap-1.5" onSubmit={(e) => { e.preventDefault(); add(text); }}>
                <input value={text} onChange={(e) => setText(e.target.value)} maxLength={MAX_TAG_LENGTH} placeholder={d.tag_new_placeholder} aria-label={d.tag_new_placeholder}
                  spellCheck={false} autoFocus={free.length === 0}
                  className="h-8 min-w-0 flex-1 rounded-md border border-input bg-field px-2 text-sm outline-none focus:border-ring focus:ring-[3px] focus:ring-ring/25" />
                <Button type="submit" size="sm" disabled={!cleanTag(text)}>{d.tag_create}</Button>
              </form>
            </PopoverContent>
          </Popover>
        </div>
        {tags.length === 0 && <p className="text-xs text-muted-foreground">{d.tags_hint}</p>}
      </div>
    </FormSection>
  );
}
