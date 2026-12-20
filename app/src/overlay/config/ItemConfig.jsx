// The selected item's settings, in the dock under the canvas, split in two:
//
//   Action   Launch App      │ Configuration
//   [ keycap ]               │ Action Settings
//   Title    [……………]         │   App [……………]    Arguments [……………]
//   Show title        ( o)   │ the action's settings: a built-in action's fields, or its
//                            │ plugin's own Property Inspector
//
// Left: how the button looks (the same for every action). Right: what the action does. Always side
// by side: the window's design size leaves room for both. To change an item's action, drop another one on it.
// Kinds, type names and action filters come from the store's model (overlay or deck).
import { useState } from "react";
import { ChevronDown, ChevronUp, Pencil, Plus, SlidersHorizontal, X } from "lucide-react";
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
import { kindColor } from "@/lib/kinds";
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
      <div className={cn("press rounded-[24px] p-[3px] transition-transform hover:-translate-y-0.5", active === false && "opacity-60 saturate-50")}
        style={{ background: `linear-gradient(160deg, color-mix(in oklab, ${color} 55%, white), ${color})`, boxShadow: `0 10px 28px -10px ${color}` }}>
        <IconPicker value={value ?? null} onChange={onChange} contextKey={contextKey}
          className={cn("rounded-[21px] border-0 bg-card shadow-none hover:bg-card", small ? "size-[64px]" : "size-[84px]")} imageClassName={small ? "size-8" : "size-11"} />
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
          <Button variant={recording ? "secondary" : "outline"} size="sm" className="h-7 w-20 justify-center px-2" onClick={record}>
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
      {(error || conflict) && <p className="text-xs text-destructive">{error || t.item_key_conflict}</p>}
    </>
  );
}

/// A button as a keycap that opens the icon picker, its title drawn on it. `active`: for a
/// multi-state key, whether this one's state is the one being edited (`caption` names it).
function Keycap({ value, onChange, contextKey, title, caption, active, onActivate }) {
  return (
    <div className="flex flex-col items-center gap-1.5" onClickCapture={onActivate}>
      <IconPicker value={value ?? null} onChange={onChange} contextKey={contextKey} side="right" align="end"
        imageClassName={cn("size-8", title && "-mt-3")}
        className={cn("group relative size-[84px] min-w-[84px] overflow-hidden rounded-xl border-border bg-raised p-0 shadow-lift hover:border-[var(--c)] hover:bg-raised",
          active && "ring-2 ring-[var(--c)]", active === false && "opacity-60")}>
        {title && <span className="absolute inset-x-1.5 bottom-1.5 truncate text-center text-[10px] font-medium leading-tight text-foreground">{title}</span>}
        <span aria-hidden className="absolute inset-0 flex flex-col items-center justify-center gap-0.5 bg-black/70 text-[10px] font-medium text-white opacity-0 transition-opacity group-hover:opacity-100">
          <Pencil className="text-[var(--c)]" />{strings.sliceConfig.change_icon}
        </span>
      </IconPicker>
      {caption && <span className={cn("max-w-[84px] truncate text-[11px] font-medium", active ? "text-foreground" : "text-muted-foreground")}>{caption}</span>}
    </div>
  );
}

/// The settings of one action, as cells of the right panel's grid: its declared fields, then its
/// plugin's own page. `children`: rows the item adds after the action's (a dial's range).
function ActionSettings({ def, inputs, setInput, onCommitField, instanceId, children }) {
  const page = !!def?.inputs?.some((f) => f.type === "plugin_settings");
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
    <div className="col-span-full flex min-h-40 flex-col items-center justify-center gap-1 rounded-xl border border-dashed border-border px-6 py-6 text-center">
      <span className="mb-2 flex size-10 items-center justify-center rounded-full border border-border bg-card text-muted-foreground"><SlidersHorizontal className="size-4" /></span>
      <p className="text-sm font-medium">{strings.sliceConfig.no_settings}</p>
      <p className="max-w-xs text-xs text-muted-foreground">{strings.sliceConfig.no_settings_hint}</p>
    </div>
  );
}

/// What a folder or dial slot holds, as chips, and the button that opens it.
function Contents({ items, note, label, onOpen }) {
  return (
    <Row label={strings.sliceConfig.contents_label} className="col-span-full">
      {note && <p className="w-full text-muted-foreground">{note}</p>}
      {items.map((c) => (
        <span key={c.id} className="inline-flex h-7 max-w-48 items-center gap-2 rounded bg-card px-2 ring-1 ring-border">
          <InkIcon value={c.icon ?? null} className="size-3.5 shrink-0" fallback={<span className="size-1.5 shrink-0 rounded-full bg-current" />} />
          <span className="truncate">{c.label || strings.common.unnamed}</span>
        </span>
      ))}
      <Button variant="outline" size="sm" className="h-7" onClick={onOpen}><Pencil /> {label}</Button>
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
  return (
    <FormLayout.Provider value="stack">
      <div className="min-h-0 flex-1 overflow-hidden" style={{ "--c": kindColor(type) }}>
        <div className="flex h-full">
          {/* How the button looks. */}
          <aside className="flex w-[300px] shrink-0 flex-col gap-4 overflow-y-auto border-r border-border bg-raised/50 p-4 scroll-thin">
            <div className="flex items-center justify-between gap-2 border-b border-border pb-3">
              <div className="min-w-0">
                <span className="mb-1 block text-[10px] font-semibold uppercase tracking-wider text-muted-foreground">{s.action_label}</span>
                <div className="flex min-w-0 items-center gap-2">
                  <span aria-hidden className="size-2 shrink-0 rounded-full bg-[var(--c)]" />
                  <span className="truncate text-sm font-semibold">{def?.label ?? typeName}</span>
                </div>
              </div>
              <span className="shrink-0 rounded-md border border-border bg-card px-2 py-0.5 text-[11px] font-medium text-muted-foreground">
                {states ? s.badge_states.replace("{n}", String(states.length)) : s.badge_single}
              </span>
            </div>

            <div className="flex flex-col gap-1.5">
              <span className="text-xs font-medium text-muted-foreground">{states ? s.icons_label : s.icon_label}</span>
              <div className={cn("flex flex-wrap items-start justify-center gap-4 rounded-xl border border-border bg-card/60 px-3", states ? "py-1" : "py-4")}>
                {states ? states.map((_, idx) => (
                  <Keycap key={idx} {...keycapProps(idx)} value={idx === 0 ? item.icon : states[idx]?.icon} onChange={(v) => setStateField(idx, "icon", v)}
                    contextKey={`overlay:${item.id}:state:${idx}`} caption={caption(idx)} active={activeState === idx} onActivate={() => setActiveState(idx)} />
                )) : (
                  <Keycap {...keycapProps(0)} value={item.icon} onChange={(v) => commit(() => { item.icon = v; })} contextKey={`overlay:${item.id}:icon`} />
                )}
              </div>
            </div>

            <Row label={titleLabel}>
              <Input aria-label={titleLabel} className="h-8 w-full" value={titleValue ?? ""} placeholder={def?.label ?? s.title_label}
                spellCheck={false} onChange={(e) => setTitle(e.target.value)} />
            </Row>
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
          </aside>

          {/* What the action does. */}
          <div className="@container flex min-w-0 flex-1 flex-col overflow-y-auto p-4 scroll-thin">
            <div className="mb-4 flex items-end justify-between gap-3 border-b border-border pb-3">
              <div>
                <span className="mb-0.5 block text-[10px] font-semibold uppercase tracking-wider text-muted-foreground">{s.config_eyebrow}</span>
                <h2 className="text-sm font-semibold">{s.settings_title}</h2>
              </div>
              {pluginName && <span className="truncate text-[11px] text-muted-foreground">{pluginName}</span>}
            </div>
            <div className="grid grid-cols-1 content-start gap-x-6 gap-y-4 @lg:grid-cols-2">
              {def?.disabled && <p className="col-span-full text-destructive">{s.disabled_by_nervedeck.replace("{reason}", def.disabled)}</p>}
              {filter && def && <div className="col-span-full empty:hidden"><ActionNeeds pluginId={def.pluginId} openPluginSetup={configStore?.openPluginSetup} openPlugin={configStore?.openPlugin} /></div>}
              {/* A dial slot's layout is what it does, so it sits here, not with the looks. */}
              {(extra || type === "dial_slot") && (
                <div className="col-span-full">{extra ?? <DialLayoutSwitch item={item} commit={commit} />}</div>
              )}
              {body}
            </div>
          </div>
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
    <Row label={label}>
      <NumberField className="w-full" label={label} value={kind[key] ?? fallback} onChange={(n) => commit(() => { kind[key] = n; })} />
    </Row>
  );
  return (
    <>
      {num(t.dial_min, "min", 0)}
      {num(t.dial_max, "max", 100)}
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
        <div className={cn("flex w-full flex-col gap-1 rounded", over && "bg-primary/10")}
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
                className={cn("flex h-7 items-center gap-1 rounded bg-card pr-1 ring-1 ring-border", idx === at && "ring-[var(--c)]", dragIdx === idx && "opacity-50")}>
                <button type="button" aria-pressed={idx === at} onClick={() => setPicked(idx)}
                  className="flex h-full min-w-0 flex-1 items-center gap-2 pl-2 text-left outline-none focus-visible:underline">
                  <span className="w-4 shrink-0 text-muted-foreground tabular-nums">{idx + 1}</span>
                  <InkIcon value={d?.icon ?? null} className="size-3.5 shrink-0" fallback={<span className="size-1.5 shrink-0 rounded-full bg-current" />} />
                  <span className="truncate">{d?.label ?? s.action_select_placeholder}</span>
                </button>
                <Button variant="ghost" size="icon" className="size-6" disabled={idx === 0} aria-label="↑" onClick={() => move(idx, idx - 1)}><ChevronUp /></Button>
                <Button variant="ghost" size="icon" className="size-6" disabled={idx === count - 1} aria-label="↓" onClick={() => move(idx, idx + 1)}><ChevronDown /></Button>
                <Button variant="ghost" size="icon" className="size-6 text-destructive hover:bg-destructive/10 hover:text-destructive" aria-label={s.delete} title={s.delete}
                  onClick={() => commit(() => { kind.actions.splice(idx, 1); })}><X /></Button>
              </div>
            );
          })}
          <Button variant="outline" size="sm" className="h-7 self-start" title={t.workflow_hint} onClick={() => add()}><Plus /> {t.add_node}</Button>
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
