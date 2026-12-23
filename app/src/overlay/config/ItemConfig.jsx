// The selected item's settings, in the dock under the canvas:
//
//   [cap] Launch App · Plugin name
//   ╭ [ keycap ]  Title [………] ╮   App [……………]    Arguments [……………]
//   ╰ Show title          ( o) ╯   the action's settings: a built-in action's fields, or its
//                                  plugin's own Property Inspector
//
// Left, on a tint of the action's colour: how the button looks (the same for every action). Right:
// what the action does. Always side by side: the window's design size leaves room for both. To
// change an item's action, drop another one on it.
// Kinds, type names and action filters come from the store's model (overlay or deck).
import { useState } from "react";
import { ChevronDown, ChevronUp, Pencil, Plus, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { NativeSelect } from "@/components/ui/native-select";
import { InkIcon } from "@/components/Icon";
import { IconPicker } from "@/components/IconPicker";
import { getActionsByPlugin, inputVisible, withDefaults } from "@/lib/actions";
import { strings } from "@/lib/i18n";
import { api } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { ActionInputs, adoptOnCommit } from "./actionInputs";
import { FIELD, FormLayout, InfoLabel, NumberField, Row, SwitchRow } from "./form";
import { PluginSettingsFrame } from "./PluginSettingsFrame";
import { actionColor, kindColor } from "@/lib/kinds";
import { useSwallowKeys } from "@/lib/swallowKeys";
import { DialLayoutSwitch } from "@/deck/config/DialSlotItems";
import { singleAction, slotItems } from "@/deck/config/dialSlot";
import { getAction, newStep, ringItems, setLockedAngle } from "./items";
import { useOverlayEditor } from "./store";
import { ActionNeeds } from "@/components/PluginNeeds";
import { useOptionalConfigStore } from "@/config/store";
import { isItemKey, keyLabel, normalizeVk, ringKeys, vkOf } from "../runtime/quickkeys";
import { userError, isCancelled } from "@/lib/userError";

/// Cells that count as content (the deck's grid also holds empties and a back tile).
export const contentCount = (items) => (items ?? []).filter((i) => !["empty", "back"].includes(i.kind?.type)).length;

/// A pop-up of every pickable action of `filterType`, grouped by plugin. A plugin that needs
/// setup is listed with its actions disabled, so it's clear where they went.
function ActionSelect({ value, onValueChange, filterType, label }) {
  return (
    <NativeSelect aria-label={label} wrapperClassName="w-full" value={value ?? ""} onValueChange={onValueChange}
      placeholder={strings.sliceConfig.action_select_placeholder}>
      {getActionsByPlugin(filterType).map((plugin) => (
        <optgroup key={plugin.pluginId} label={plugin.setupRequired ? `${plugin.pluginName} (${strings.plugins.setup_required_badge})` : plugin.pluginName}>
          {plugin.items.map((a) => <option key={a.id} value={a.id} disabled={plugin.setupRequired && a.id !== value}>{a.label}</option>)}
        </optgroup>
      ))}
    </NativeSelect>
  );
}

/// The icon well that opens the icon picker; `caption` names a key state.
export function BigIconTile({ value, onChange, contextKey, caption, active, onActivate, color = "var(--kind-key)", small = false }) {
  return (
    <div className="flex flex-col items-center gap-1.5" onClickCapture={onActivate}>
      <div className={cn("cap-solid rounded-[24px] p-1", active === false && "opacity-60 saturate-50")} style={{ "--c": color }}>
        <IconPicker value={value ?? null} onChange={onChange} contextKey={contextKey}
          className={cn("rounded-[20px] border-0 bg-card shadow-none hover:bg-card", small ? "size-[64px]" : "size-[84px]")} imageClassName={small ? "size-8" : "size-11"} />
      </div>
      {caption && <span className={cn("text-xs font-semibold", active ? "text-foreground" : "text-muted-foreground")}>{caption}</span>}
    </div>
  );
}

/// The overlay item's key (quickkeys.js): recorded through the backend like a trigger, one key
/// without modifiers, stored as "k:<vk>". Unset, it shows the number the ring gives it.
function ItemKeyRow({ item, ring, numberKeys, commit, children }) {
  const t = strings.overlay;
  const [recording, setRecording] = useState(false);
  const [error, setError] = useState("");
  useSwallowKeys(recording);
  const own = vkOf(item.key);
  const auto = ringKeys(ring, numberKeys)[ring.findIndex((i) => i.id === item.id)];
  const conflict = own != null && ring.some((i) => i.id !== item.id && vkOf(i.key) != null && normalizeVk(vkOf(i.key)) === normalizeVk(own));
  const shown = own != null ? keyLabel(own) : auto != null ? t.item_key_auto.replace("{key}", keyLabel(auto)) : t.item_key_none;
  const record = async () => {
    if (recording) return;
    setRecording(true);
    setError("");
    try {
      const inputs = JSON.parse(await api.captureBinding()).inputs ?? [];
      const vk = inputs.length === 1 ? vkOf(inputs[0]) : null;
      if (!isItemKey(vk)) setError(t.item_key_invalid);
      else commit(() => { item.key = `k:${vk}`; });
    } catch (e) {
      if (!isCancelled(e)) setError(userError(e));
    } finally {
      setRecording(false);
    }
  };
  const clear = () => {
    if (recording) api.cancelCaptureBinding?.().catch(() => {});
    commit(() => { delete item.key; });
  };
  return (
    <>
      {/* One line, as tall as the deck's Show title switch, which has this place there. */}
      <div className="flex min-h-9 min-w-0 items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground [&_span]:text-xs [&_span]:text-inherit">
          <InfoLabel title={t.item_key} hint={t.item_key_hint} />
          <Button variant={recording ? "secondary" : "outline"} size="sm" className="h-7 min-w-20 justify-center px-2" onClick={record}
            aria-label={`${t.item_key}: ${recording ? strings.topBar.recording_short : shown}`}>
            <span className={cn("truncate !text-xs", own == null && !recording && "text-muted-foreground")}>
              {recording ? strings.topBar.recording_short : shown}
            </span>
          </Button>
          {(own != null || recording) && (
            <Button variant="ghost" size="icon" className="size-7 shrink-0" aria-label={strings.common.clear} title={strings.common.clear} onClick={clear}><X /></Button>
          )}
        </div>
        {children}
      </div>
      {(error || conflict) && <p role="alert" className="text-xs text-destructive">{error || t.item_key_conflict}</p>}
    </>
  );
}

/// A button as a keycap that opens the icon picker, its title drawn on it. `active`: for a
/// multi-state key, whether this one's state is the one being edited (`caption` names it).
function Keycap({ value, onChange, contextKey, title, caption, active, onActivate, small = false }) {
  return (
    <div className="flex shrink-0 flex-col items-center gap-1" onClickCapture={onActivate}>
      <IconPicker value={value ?? null} onChange={onChange} contextKey={contextKey} side="right" align="end"
        /* The size a deck key draws it at. */
        imageClassName={cn(small ? "size-8" : "size-11", title && "-mt-3")}
        className={cn("group relative overflow-visible rounded-2xl border-0 bg-card p-0 shadow-[inset_0_0_0_1px_var(--border),inset_0_-3px_0_var(--cap-lip),var(--shadow-soft)] hover:bg-card",
          small ? "size-16 min-w-16" : "size-[84px] min-w-[84px]",
          active && "outline-2 outline-offset-2 outline-[var(--select)]", active === false && "opacity-70")}>
        {title && <span className="absolute inset-x-1.5 bottom-2 truncate text-center text-[11px] font-semibold leading-tight text-foreground">{title}</span>}
        <span aria-hidden className="cap absolute -bottom-1.5 -right-1.5 flex size-6 items-center justify-center rounded-lg opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100"><Pencil className="size-3.5" /></span>
      </IconPicker>
      {caption && <span className={cn("max-w-[84px] truncate text-xs font-medium", active ? "text-foreground" : "text-muted-foreground")}>{caption}</span>}
    </div>
  );
}

/// The settings of one action, as cells of the right panel's grid: its declared fields, then its
/// plugin's own page. `children`: rows the item adds after the action's (a dial's range).
const hasPluginPage = (def) => !!def?.inputs?.some((f) => f.type === "plugin_settings");
function ActionSettings({ def, inputs, setInput, onCommitField, instanceId, children }) {
  const page = hasPluginPage(def);
  const fields = !!def?.inputs?.some((f) => f.type !== "plugin_settings" && inputVisible(f, inputs)) || !!children;
  return (
    <>
      {def && <ActionInputs def={def} inputs={inputs} setInput={setInput} onCommitField={onCommitField} />}
      {children}
      {page && <PluginSettingsFrame pluginId={def.pluginId} actionId={def.id} instanceId={instanceId} className="col-span-full rounded-xl border border-border" />}
      {!page && !fields && <NoSettings />}
    </>
  );
}

function NoSettings() {
  return (
    <div className="col-span-full flex min-h-36 flex-col items-center justify-center gap-1 text-center">
      <p className="text-[15px] font-semibold">{strings.sliceConfig.no_settings}</p>
      <p className="text-sm text-muted-foreground">{strings.sliceConfig.no_settings_hint}</p>
    </div>
  );
}

/// What a folder or dial slot holds, as chips, and the button that opens it.
function Contents({ items, note, label, onOpen }) {
  return (
    <Row label={strings.sliceConfig.contents_label} className="col-span-full">
      {note && <p className="w-full text-muted-foreground">{note}</p>}
      {items.map((c) => (
        <span key={c.id} className="inline-flex h-8 max-w-48 items-center gap-2 rounded-lg bg-muted px-2.5">
          <InkIcon value={c.icon ?? null} className="size-3.5 shrink-0" fallback={<span className="size-1.5 shrink-0 rounded-full bg-current" />} />
          <span className="truncate">{c.label || strings.common.unnamed}</span>
        </span>
      ))}
      <Button variant="outline" size="sm" onClick={onOpen}><Pencil /> {label}</Button>
    </Row>
  );
}

/// `extra`: more rows for the item itself (a single dial slot's layout switch).
export function ItemConfig({ item, extra = null }) {
  const { model, profile, path, commit, index, setSelectedId, setPath, ring, overlaySettings } = useOverlayEditor();
  const configStore = useOptionalConfigStore();
  const [activeState, setActiveState] = useState(0);
  // A single dial is edited in place: its action's own form, with the layout switch in the item's rows.
  const inner = singleAction(item);
  if (inner) return <ItemConfig key={inner.id} item={inner} extra={<DialLayoutSwitch item={item} commit={commit} />} />;
  const kind = item.kind ?? {};
  const type = kind.type ?? "key";
  const filter = model.ACTION_FILTER[type];
  const def = filter ? getAction(kind.action_type) : null;
  const s = strings.sliceConfig;
  const t = strings.overlay;
  const typeName = model.typeNames[type] ?? type;

  const setAngle = (n) => commit((p) => { setLockedAngle(ringItems(p, path), item, Math.round(n)); });

  // A key with several states: one well per state. State 0 is what the canvas shows, so it
  // writes through to the item's own icon and label.
  const states = type === "key" && (kind.states?.length ?? 0) > 1 ? kind.states : null;
  const setStateField = (idx, field, val) => commit(() => {
    if (states[idx]) states[idx][field] = val;
    if (idx === 0) item[field] = val;
  });
  const caption = (idx) => model.stateCaption(states, idx);
  const titleValue = states ? (activeState === 0 ? item.label : states[activeState]?.label) : item.label;
  const setTitle = (v) => (states ? setStateField(activeState, "label", v) : commit(() => { item.label = v; }));
  const open = () => { setPath([...path, item.id]); setSelectedId(null); };
  const titleLabel = states ? `${s.title_label} (${caption(activeState)})` : s.title_label;

  let body;
  if (type === "multi") {
    body = <Workflow item={item} commit={commit} />;
  } else if (type === "folder") {
    const items = (kind[model.itemsKey] ?? []).filter((i) => !["empty", "back"].includes(i.kind?.type));
    body = <Contents items={items} note={t.folder_count.replace("{n}", String(contentCount(kind[model.itemsKey])))} label={t.open_folder} onOpen={open} />;
  } else if (type === "dial_slot") {
    const d = strings.deck.dial_slot;
    body = <Contents items={slotItems(kind).filter(Boolean)} note={d[`hint_${kind.layout ?? "single"}`]} label={d.edit} onOpen={open} />;
  } else if (type === "link") {
    body = (
        <Row label={t.link_target} className="col-span-full">
          <NativeSelect aria-label={t.link_target} wrapperClassName={FIELD} value={kind.profile_id ?? ""}
            onValueChange={(v) => commit(() => { kind.profile_id = v; })} placeholder={t.link_placeholder}>
            {/* A deck only sees profiles of its own type, so a link can only go to one of them. */}
            {(index?.profiles ?? []).filter((p) => p.id !== profile.id && (model.itemsKey !== "slices" || (p.type ?? "grid") === (profile.type ?? "grid"))).map((p) => (
              <option key={p.id} value={p.id}>{p.name || strings.common.unnamed}</option>
            ))}
          </NativeSelect>
        </Row>
    );
  } else {
    body = (
      <ActionSettings def={def} instanceId={item.id} inputs={def ? (kind.inputs = withDefaults(def, kind.inputs ?? {})) : {}}
        setInput={(k, v) => commit(() => { kind.inputs[k] = v; })}
        onCommitField={type === "key" ? adoptOnCommit({ def, item, commit }) : undefined}>
        {type === "dial" ? <DialRange kind={kind} commit={commit} /> : null}
      </ActionSettings>
    );
  }

  const pluginName = def?.pluginId !== "nervedeck-actions" ? def?.pluginName : null;
  const showTitle = model.titleToggle ? (item.show_title == null ? !!profile.show_labels : !!item.show_title) : false;
  const keycapProps = (idx) => ({ title: showTitle ? (idx === 0 ? item.label : states?.[idx]?.label) : null });
  // A plugin's page is drawn for the Stream Deck app's wider panel: it gets the room the looks can spare.
  const wide = hasPluginPage(def);
  const color = def ? actionColor(def) : kindColor(type);
  const TypeIcon = model.TYPE_ICONS[type];
  return (
    <FormLayout.Provider value="stack">
      <div className="flex min-h-0 flex-1 flex-col" style={{ "--c": color }}>
        <header className="flex h-14 shrink-0 items-center gap-3 px-4">
          <span aria-hidden className="cap flex size-8 shrink-0 items-center justify-center rounded-[10px]">
            {def ? <InkIcon value={def.icon ?? null} className="size-4" fallback={TypeIcon ? <TypeIcon className="size-4" /> : null} /> : TypeIcon ? <TypeIcon className="size-4" /> : null}
          </span>
          <h2 className="min-w-0 truncate text-[15px] font-bold">{def?.label ?? typeName}</h2>
          {(pluginName || states) && (
            <span className="shrink-0 text-sm text-muted-foreground">{[pluginName, states && s.badge_states.replace("{n}", String(states.length))].filter(Boolean).join(" · ")}</span>
          )}
        </header>
        <div className="flex min-h-0 flex-1 gap-2 px-3 pb-3">
          {/* How the button looks. */}
          <section aria-label={s.look_label}
            className={cn("flex max-h-full shrink-0 flex-col gap-2 self-start overflow-y-auto rounded-xl bg-[color-mix(in_oklab,var(--c)_9%,var(--card))] p-3 scroll-thin dark:bg-[color-mix(in_oklab,var(--c)_12%,var(--card))]", wide ? "w-[236px]" : "w-[296px]")}>
            {states && (
              <div role="group" aria-label={s.icons_label} className="flex shrink-0 gap-4 overflow-x-auto p-1 scroll-thin">
                {states.map((_, idx) => (
                  <Keycap key={idx} small={wide} {...keycapProps(idx)} value={idx === 0 ? item.icon : states[idx]?.icon} onChange={(v) => setStateField(idx, "icon", v)}
                    contextKey={`overlay:${item.id}:state:${idx}`} caption={caption(idx)} active={activeState === idx} onActivate={() => setActiveState(idx)} />
                ))}
              </div>
            )}
            <div className={cn("flex gap-4", wide ? "flex-col gap-2" : "items-center")}>
              {!states && <Keycap {...keycapProps(0)} value={item.icon} onChange={(v) => commit(() => { item.icon = v; })} contextKey={`overlay:${item.id}:icon`} />}
              <Row label={titleLabel} className={wide ? "w-full" : "flex-1"}>
                <Input aria-label={titleLabel} className="w-full" value={titleValue ?? ""} placeholder={def?.label ?? s.title_label}
                  spellCheck={false} onChange={(e) => setTitle(e.target.value)} />
              </Row>
            </div>
            {model.titleToggle && (
              /* Matching the profile's Show labels clears the override so the tile follows it again. */
              <SwitchRow label={s.show_title} checked={showTitle}
                onCheckedChange={(v) => commit(() => { item.show_title = v === !!profile.show_labels ? null : v; })} />
            )}
            {model.itemsKey === "items" && (
              <ItemKeyRow item={item} ring={ring ?? []} numberKeys={overlaySettings?.numberKeys !== false} commit={commit}>
                {/* Only while the item's angle is locked. */}
                {item.angle != null && (
                  <label title={t.angle} className="flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground">
                    {t.angle_short}
                    <NumberField className="h-7 w-16" min={0} max={359} label={t.angle} value={item.angle} onChange={setAngle} />
                  </label>
                )}
              </ItemKeyRow>
            )}
          </section>

          {/* What the action does. */}
          <section aria-label={s.settings_title} className={cn("@container flex min-w-0 flex-1 flex-col overflow-y-auto scroll-thin", !wide && "px-3 pt-1")}>
            <div className="grid grid-cols-1 content-start gap-x-6 gap-y-4 @md:grid-cols-2">
              {def?.disabled && <p className="col-span-full text-destructive">{s.disabled_by_nervedeck.replace("{reason}", def.disabled)}</p>}
              {filter && def && <div className="col-span-full empty:hidden"><ActionNeeds pluginId={def.pluginId} openPluginSetup={configStore?.openPluginSetup} openPlugin={configStore?.openPlugin} /></div>}
              {/* A dial slot's layout is what it does, so it sits here, not with the looks. */}
              {(extra || type === "dial_slot") && (
                <div className="col-span-full">{extra ?? <DialLayoutSwitch item={item} commit={commit} />}</div>
              )}
              {body}
            </div>
          </section>
        </div>
      </div>
    </FormLayout.Provider>
  );
}

/// The range a dial's value runs over (the overlay's scale and a hardware display's bar), and its unit.
/// How far one tick turns it is the action's own `step` setting.
function DialRange({ kind, commit }) {
  const t = strings.overlay;
  const num = (label, key, fallback) => (
    <Row label={label} className="flex-1">
      <NumberField className="w-full" label={label} value={kind[key] ?? fallback} onChange={(n) => commit(() => { kind[key] = n; })} />
    </Row>
  );
  return (
    <>
      <div className="col-span-full flex gap-3">
        {num(t.dial_min, "min", 0)}
        {num(t.dial_max, "max", 100)}
      </div>
      <Row label={t.dial_unit}>
        <Input aria-label={t.dial_unit} className="w-full" value={kind.unit ?? ""}
          onChange={(e) => commit(() => { kind.unit = e.target.value || null; })} />
      </Row>
    </>
  );
}

/// A workflow: its steps top to bottom in the order they run, then the picked step's settings.
/// Click a step to edit it, drag it (or use its arrows) to reorder, drop a key action from the
/// action list on the list to append. cids travel with steps.
function Workflow({ item, commit }) {
  const kind = item.kind;
  kind.actions = kind.actions ?? [];
  const configStore = useOptionalConfigStore();
  const [picked, setPicked] = useState(0);
  const [dragIdx, setDragIdx] = useState(null);
  const [over, setOver] = useState(false);
  const s = strings.sliceConfig;
  const t = strings.overlay;
  const count = kind.actions.length;
  const at = Math.min(picked, count - 1);
  const step = kind.actions[at];
  const def = step ? getAction(step.action_type) : null;

  const move = (from, to) => {
    if (to < 0 || to >= count || from === to) return;
    commit(() => { kind.actions.splice(to, 0, ...kind.actions.splice(from, 1)); });
    setPicked(to);
  };
  const add = (d) => { commit(() => { kind.actions.push(newStep(d)); }); setPicked(count); };
  const addFromPayload = (payload) => {
    if (!payload?.startsWith("action:")) return;
    const d = getAction(payload.slice("action:".length));
    if (d?.type === "key") add(d);
  };

  return (
    <>
      <Row label={s.steps_label} className="col-span-full">
        <div className={cn("flex w-full flex-col gap-1.5 rounded-lg", over && "bg-primary-soft")}
          onDragOver={(e) => { if (e.dataTransfer.types.includes("slice-kind")) { e.preventDefault(); setOver(true); } }}
          onDragLeave={() => setOver(false)}
          onDrop={(e) => { setOver(false); if (e.dataTransfer.types.includes("slice-kind")) { e.preventDefault(); e.stopPropagation(); addFromPayload(e.dataTransfer.getData("slice-kind")); } }}>
          {kind.actions.map((a, idx) => {
            const d = getAction(a.action_type);
            return (
              <div key={a.cid ?? idx} draggable title={t.drag_step}
                onDragStart={(e) => { e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("overlay-step", String(idx)); setDragIdx(idx); }}
                onDragEnd={() => setDragIdx(null)}
                onDragOver={(e) => { if (dragIdx != null) e.preventDefault(); }}
                onDrop={(e) => { if (dragIdx != null) { e.preventDefault(); e.stopPropagation(); move(dragIdx, idx); setDragIdx(null); } }}
                className={cn("flex h-9 items-center gap-0.5 rounded-lg bg-muted pr-1", idx === at && "bg-primary-soft", dragIdx === idx && "opacity-50")}>
                <button type="button" aria-pressed={idx === at} onClick={() => setPicked(idx)}
                  className="flex h-full min-w-0 flex-1 items-center gap-2.5 rounded-lg pl-2.5 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring">
                  <span className="w-4 shrink-0 text-muted-foreground tabular-nums">{idx + 1}</span>
                  <span aria-hidden className="cap flex size-6 shrink-0 items-center justify-center rounded-[7px]" style={{ "--c": actionColor(d) }}><InkIcon value={d?.icon ?? null} className="size-3.5" /></span>
                  <span className="truncate">{d?.label ?? s.action_select_placeholder}</span>
                </button>
                <Button variant="ghost" size="icon" className="size-7" disabled={idx === 0} title={strings.common.move_up} aria-label={`${strings.common.move_up}: ${d?.label ?? idx + 1}`} onClick={() => move(idx, idx - 1)}><ChevronUp /></Button>
                <Button variant="ghost" size="icon" className="size-7" disabled={idx === count - 1} title={strings.common.move_down} aria-label={`${strings.common.move_down}: ${d?.label ?? idx + 1}`} onClick={() => move(idx, idx + 1)}><ChevronDown /></Button>
                <Button variant="ghost" size="icon" className="size-7 text-destructive hover:bg-destructive/10 hover:text-destructive" aria-label={`${s.delete}: ${d?.label ?? idx + 1}`} title={s.delete}
                  onClick={() => commit(() => { kind.actions.splice(idx, 1); })}><X /></Button>
              </div>
            );
          })}
          <Button variant="outline" size="sm" className="self-start" title={t.workflow_hint} onClick={() => add()}><Plus /> {t.add_node}</Button>
        </div>
      </Row>
      {step && (
        <>
          <hr className="col-span-full border-border" />
          <Row label={s.action_label} className="col-span-full">
            <ActionSelect label={s.action_label} value={step.action_type} filterType="key"
              onValueChange={(v) => commit(() => { kind.actions[at] = { ...newStep(getAction(v)), cid: step.cid }; })} />
          </Row>
          {def && <div className="col-span-full empty:hidden"><ActionNeeds pluginId={def.pluginId} openPluginSetup={configStore?.openPluginSetup} openPlugin={configStore?.openPlugin} /></div>}
          {def && (
            <ActionSettings key={step.cid} def={def} instanceId={step.cid} inputs={(step.inputs = withDefaults(def, step.inputs ?? {}))}
              setInput={(k, v) => commit(() => { step.inputs[k] = v; })} />
          )}
        </>
      )}
    </>
  );
}
