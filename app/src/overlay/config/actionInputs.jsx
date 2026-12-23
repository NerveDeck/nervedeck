// Action input widgets for overlay items: a copy of the deck editor's renderers in
// config/SliceConfig.jsx (the deck is never edited for the overlay). Exported pieces:
// ActionInputs, adoptOnCommit (app/url/shortcut icon + launch cwd adoption).
import { KnobLoader } from "@/components/KnobLoader";
import { useEffect, useId, useRef, useState } from "react";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { Button } from "@/components/ui/button";
import { Combobox } from "@/components/ui/combobox";
import { NativeSelect } from "@/components/ui/native-select";
import { api } from "@/lib/tauri";
import { strings } from "@/lib/i18n";
import { inputVisible } from "@/lib/actions";
import { comboKeys, comboOf } from "@/lib/combo";
import { IS_LINUX, IS_MAC } from "@/lib/platform";
import { cn } from "@/lib/utils";
import { ButtonGroup, FIELD, Row, StackedRow, SwitchRow } from "./form";
import { PlaceholderMenu } from "./PlaceholderMenu";
import { RecordButton } from "./RecordButton";
import { userError } from "@/lib/userError";

/// Field-commit side effects shared by every item kind with an action.
/// Plugin queries went with the old plugin contract (a Stream Deck plugin is configured in its Property Inspector).
const noQuery = () => Promise.reject(new Error("Queries are not supported"));

export function adoptOnCommit({ def, item, commit }) {
  return (key, val) => {
    const actionId = item.kind.action_type;
    maybeAdoptAppIcon({ def, actionId, key, path: val, slice: item, commit });
    maybeAdoptUrlIcon({ def, actionId, key, val, slice: item, commit });
    maybeAdoptShortcutIcon({ actionId, key, path: val, slice: item, commit });
    maybeAdoptAppCwd({ actionId, key, val, slice: item, commit });
  };
}

function comboboxValue(input) {
  if (input && typeof input === "object") {
    const value = String(input.value ?? "");
    return { ...input, label: String(input.label ?? value), value };
  }
  const value = String(input ?? "");
  return { label: value, value };
}

async function maybeAdoptAppIcon({ def, actionId, key, path, slice, commit }) {
  // Fires for the launch action's single app/path combobox. It stores either
  // a typed executable path or a selected installed-app path.
  if (actionId !== "launch" || key !== "path") return;
  const selected = comboboxValue(path);
  // Explorer's "Copy as path" wraps the path in double quotes.
  const exe = selected.value.trim().replace(/^"+|"+$/g, "").trim();
  const fallbackExe = String(selected.executable ?? "").trim();
  const canExtract = IS_MAC
    ? /\.app\/?$/i.test(exe)
    : IS_LINUX
      // A desktop entry's Icon, or the entry that runs this program.
      ? exe.endsWith(".desktop") || /^[\w./~+-]+$/.test(exe)
      : exe.toLowerCase().endsWith(".exe") || exe.startsWith("shell:AppsFolder\\");
  if (!canExtract) return;
  const cur = slice.icon ?? null;
  // Keep a hand-picked icon; replace the default or one we auto-adopted earlier.
  const auto = slice.kind.inputs.auto_icon ?? null;
  if (cur && cur !== def?.icon && cur !== auto) return;
  const adopt = (ref) => commit(() => { slice.icon = ref; slice.kind.inputs.auto_icon = ref; });
  try {
    const ref = await api.extractAppIcon(exe);
    if (ref) adopt(ref);
  } catch (e) {
    if (fallbackExe && fallbackExe.toLowerCase().endsWith(".exe") && fallbackExe.toLowerCase() !== exe.toLowerCase()) {
      try {
        const ref = await api.extractAppIcon(fallbackExe);
        if (ref) {
          adopt(ref);
          return;
        }
      } catch (fallbackErr) {
        console.debug("extractAppIcon fallback skipped:", fallbackErr);
      }
    }
    console.debug("extractAppIcon skipped:", e);
  }
}

/// Stash the picked installed app's "Start in" folder onto `inputs.cwd` so
/// execution launches it there instead of inheriting NerveDeck's own working
/// directory — apps that resolve resources relative to their own install/bin
/// folder (OBS is the canonical example) fail to start otherwise. Also clears
/// any stale `cwd` when the typed path no longer matches one of the known
/// installed-app suggestions.
async function maybeAdoptAppCwd({ actionId, key, val, slice, commit }) {
  if (actionId !== "launch" || key !== "path") return;
  try {
    const apps = await loadInstalledApps();
    const needle = comboboxValue(val).value;
    const match = (Array.isArray(apps) ? apps : []).find(a => a.value === needle);
    commit(() => { slice.kind.inputs.cwd = match?.working_dir ?? null; });
  } catch (e) {
    console.debug("resolve app cwd skipped:", e);
  }
}

async function maybeAdoptUrlIcon({ def, actionId, key, val, slice, commit }) {
  if (actionId !== "open-url") return;
  // Resolve the actual URL: for a preset pick use the preset value directly;
  // for the custom URL field use the typed value.
  const url = (key === "url" ? val : key === "preset" && val !== "__custom__" ? val : null)?.trim();
  if (!url || !url.startsWith("http")) return;
  // Always update the icon when the URL/preset changes — URL presets should
  // always show the site's own favicon regardless of what icon is currently set.
  try {
    const ref = await api.fetchUrlFavicon(url);
    if (ref) commit(() => { slice.icon = ref; });
  } catch (e) {
    console.debug("fetchUrlFavicon skipped:", e);
  }
}

/// Parse a `.lnk`/`.url` shortcut path (set/edited on a "Launch Shortcut"
/// slice) into its target + icon, then adopt both onto the slice: the icon is
/// stored like any other custom icon, and the resolved target is stashed on
/// `resolved_target` as a read-only preview. Execution re-parses the shortcut
/// file itself every run, so this is only ever a config-time convenience.
async function maybeAdoptShortcutIcon({ actionId, key, path, slice, commit }) {
  if (actionId !== "launch-shortcut" || key !== "shortcut_path") return;
  const shortcutPath = (path ?? "").trim();
  if (!shortcutPath) return;
  try {
    const { kind, target, icon } = JSON.parse(await api.resolveShortcut(shortcutPath));
    commit(() => {
      if (icon) slice.icon = icon;
      slice.kind.inputs.resolved_target = kind === "url" ? target : (target ?? "");
    });
  } catch (e) {
    console.debug("resolveShortcut skipped:", e);
  }
}

/// The shortcut an action sends. A click (or Enter) listens, the next combo is it, then the field is
/// an ordinary button again: Tab goes on to the next one instead of being recorded.
function ShortcutField({ field, value, setValue }) {
  const [recording, setRecording] = useState(false);
  const onKeyDown = (e) => {
    if (!recording) return;
    e.preventDefault();
    e.stopPropagation();
    // The Enter that started it may still be down.
    const combo = e.repeat ? null : comboOf(e);
    if (combo) { setValue(combo); setRecording(false); }
  };
  return (
    <Row label={field.label}>
      <RecordButton name={field.label} recording={recording} recordingText={strings.sliceConfig.keybind_recording}
        keys={comboKeys(value)} placeholder={strings.sliceConfig.keybind_placeholder} className={cn(FIELD, "h-9")}
        onClick={() => setRecording((on) => !on)} onBlur={() => setRecording(false)} onKeyDown={onKeyDown} />
    </Row>
  );
}

/// The inputs an action declares, one `Row` each (laid out as the `FormLayout` around them says).
/// A plugin's own settings page (`plugin_settings`) is not one of them: PluginSettingsFrame shows it.
/// `hide`: input keys the editor shows elsewhere (a dial's `step` is the Range's Step).
export function ActionInputs({ def, inputs, setInput, onCommitField, hide }) {
  return (def?.inputs ?? []).filter(f => !hide?.includes(f.key) && inputVisible(f, inputs) && f.type !== "plugin_settings").map(field => (
    <ActionInput key={field.key} field={field} value={inputs[field.key]}
      def={def} inputs={inputs}
      setValue={(v) => setInput(field.key, v)}
      onCommit={onCommitField ? (v) => onCommitField(field.key, v) : undefined} />
  ));
}

const fieldClass = cn(FIELD, "h-8");

/// A control with its error message under it, both right-aligned. The message is read out when it
/// appears, and again with the control.
function WithError({ error, children }) {
  const id = useId();
  return (
    <div role="group" aria-describedby={error ? id : undefined} className="flex w-full min-w-0 flex-col items-end gap-1">
      {children}
      {error && <span id={id} role="alert" className="text-right text-xs font-medium text-destructive">{error}</span>}
    </div>
  );
}

function ActionInput({ field, value, setValue, onCommit, def, inputs }) {
  if (field.type === "combobox") {
    return <ActionCombobox field={field} value={value} setValue={setValue} onCommit={onCommit} def={def} inputs={inputs} />;
  }
  if (field.type === "select") {
    if (field.query) {
      return <DynamicSelect field={field} value={value} setValue={setValue} def={def} inputs={inputs} />;
    }
    const opts = field.options ?? [];
    const current = String(value ?? field.default ?? opts[0]?.value ?? "");
    const pick = (v) => { setValue(v); onCommit?.(v); };
    return (
      <Row label={field.label}>
        {opts.length === 2 ? (
          // Two choices are a button group; more are a pop-up.
          <ButtonGroup label={field.label} value={current} onChange={pick}
            options={opts.map((o) => [String(o.value), o.label ?? String(o.value)])} />
        ) : (
          <NativeSelect aria-label={field.label} wrapperClassName={FIELD} className="h-8" value={current} onValueChange={pick}>
            {opts.map(o => <option key={o.value} value={String(o.value)}>{o.label ?? String(o.value)}</option>)}
          </NativeSelect>
        )}
      </Row>
    );
  }
  if (field.type === "textarea") {
    if (field.query) {
      return <QueryTextInput field={field} value={value} setValue={setValue} def={def} inputs={inputs} multiline />;
    }
    return <PlainTextarea field={field} value={value} setValue={setValue} onCommit={onCommit} />;
  }
  if (field.type === "checkbox") {
    return <SwitchRow label={field.label} checked={!!value} onCheckedChange={(v) => setValue(!!v)} />;
  }
  if (field.type === "keybind") return <ShortcutField field={field} value={value} setValue={setValue} />;
  if (field.type === "file") {
    const browse = async () => {
      const picked = await api.pickShortcutFile();
      if (picked) { setValue(picked); onCommit?.(picked); }
    };
    return (
      <Row label={field.label}>
        <Input aria-label={field.label} value={value ?? ""} placeholder={field.placeholder ?? ""}
          onChange={(e) => setValue(e.target.value)}
          onBlur={onCommit ? (e) => onCommit(e.target.value) : undefined}
          className={fieldClass} />
        <Button type="button" variant="outline" size="sm" className="shrink-0" onClick={browse}>{strings.sliceConfig.browse}</Button>
      </Row>
    );
  }
  if (field.type === "readonly") {
    if (!value) return null;
    return (
      <Row label={field.label}>
        <span className="min-w-0 truncate text-right text-muted-foreground select-text" title={String(value)}>{String(value)}</span>
      </Row>
    );
  }
  // text (default) — if a query is declared, show a fetch button alongside the input
  if (field.query) {
    return <QueryTextInput field={field} value={value} setValue={setValue} def={def} inputs={inputs} onCommit={onCommit} />;
  }
  return <PlainText field={field} value={value} setValue={setValue} onCommit={onCommit} />;
}

/// A text field; with `placeholders: true`, the "Insert placeholder" menu after it.
function PlainText({ field, value, setValue, onCommit }) {
  const ref = useRef(null);
  const insert = (v) => { setValue(v); onCommit?.(v); };
  return (
    <Row label={field.label}>
      <Input ref={ref} aria-label={field.label} className={fieldClass} value={value ?? ""} placeholder={field.placeholder ?? ""}
        onChange={(e) => setValue(e.target.value)}
        onBlur={onCommit ? (e) => onCommit(e.target.value) : undefined} />
      {field.placeholders && <PlaceholderMenu inputRef={ref} value={value} onInsert={insert} />}
    </Row>
  );
}

function PlainTextarea({ field, value, setValue, onCommit }) {
  const ref = useRef(null);
  const insert = (v) => { setValue(v); onCommit?.(v); };
  return (
    <StackedRow label={field.label} accessory={field.placeholders ? <PlaceholderMenu inputRef={ref} value={value} onInsert={insert} /> : null}>
      <Textarea ref={ref} rows={3} aria-label={field.label} value={value ?? ""} onChange={(e) => setValue(e.target.value)} placeholder={field.placeholder ?? ""} />
    </StackedRow>
  );
}

function normalizeQuery(q) {
  if (typeof q === "string") return { id: q, args: [] };
  return { id: q?.id, args: Array.isArray(q?.args) ? q.args : [] };
}

function normalizeOption(o) {
  if (o && typeof o === "object") return { value: String(o.value), label: String(o.label ?? o.value) };
  return { value: String(o), label: String(o) };
}

function normalizeComboboxOption(option) {
  const normalized = normalizeOption(option);
  return {
    ...option,
    value: normalized.value,
    label: normalized.label,
    keywords: Array.isArray(option?.keywords) ? option.keywords.map(v => String(v)) : [],
    executable: typeof option?.executable === "string" ? option.executable : null,
    working_dir: typeof option?.working_dir === "string" ? option.working_dir : null,
  };
}

/**
 * Coerce a query result into a plain string suitable for a text/textarea input.
 *   string           → use directly
 *   [{value, label}] → first item's value
 *   [string]         → first string
 *   {value}          → .value
 *   anything else    → JSON.stringify fallback
 */
function coerceToString(res) {
  if (typeof res === "string") return res;
  if (Array.isArray(res) && res.length > 0) {
    const first = res[0];
    if (typeof first === "string") return first;
    if (first && typeof first === "object" && "value" in first) return String(first.value);
    return String(first);
  }
  if (res && typeof res === "object" && "value" in res) return String(res.value);
  return res != null ? String(res) : "";
}

/**
 * A text (or textarea) input with an optional on-demand fetch button.
 *
 * When the action descriptor declares `query` on a text/textarea input, the
 * editor renders a small fetch button (↺) next to the field. Clicking it calls
 * the plugin's query and populates the field with the returned value. The user
 * can still edit the field freely — the fetch just provides a convenient way to
 * auto-fill it from live plugin data (e.g. "current window position").
 *
 * Unlike `select` queries (which fire automatically when the dropdown opens),
 * text queries are **always manual** — they never fire on mount.
 *
 * Query result format: a plain string is used directly. An array uses the first
 * element's `.value`. An object uses `.value`. Anything else is coerced to string.
 *
 * Optional field descriptor keys:
 *   queryLabel  — label for the fetch button (default "↺")
 */
function QueryTextInput({ field, value, setValue, def, inputs, onCommit, multiline }) {
  const { id: queryId, args } = normalizeQuery(field.query);
  const pluginId = def?.pluginId;
  const deps = {};
  for (const k of args) deps[k] = inputs?.[k];

  const [loading, setLoading] = useState(false);
  const [error, setError]     = useState(null);

  const fetchValue = async () => {
    if (!pluginId || !queryId) return;
    setLoading(true);
    setError(null);
    try {
      const res = await noQuery();
      setValue(coerceToString(res));
    } catch (err) {
      setError(userError(err));
    } finally {
      setLoading(false);
    }
  };

  const buttonLabel = field.queryLabel ?? "↺";
  const fetchButton = (
    <Button
      size="sm"
      variant="outline"
      onClick={fetchValue}
      disabled={loading || !pluginId}
      title={loading ? strings.sliceConfig.query_fetch_loading : strings.sliceConfig.query_fetch_tooltip}
      className="shrink-0 px-2"
    >
      {loading ? <KnobLoader size={16} /> : buttonLabel}
    </Button>
  );
  const errorText = error && <span className="text-xs font-medium text-destructive">{error}</span>;

  if (multiline) {
    // Multi-line text is the one input that sits under its label.
    return (
      <StackedRow label={field.label} accessory={fetchButton}>
        <Textarea rows={3} aria-label={field.label} value={value ?? ""} placeholder={field.placeholder ?? ""}
          onChange={(e) => setValue(e.target.value)} />
        {errorText}
      </StackedRow>
    );
  }
  return (
    <Row label={field.label}>
      <WithError error={error}>
        <div className="flex w-full min-w-0 items-center justify-end gap-1.5">
          <Input
            aria-label={field.label}
            value={value ?? ""}
            placeholder={field.placeholder ?? ""}
            onChange={(e) => setValue(e.target.value)}
            onBlur={onCommit ? (e) => onCommit(e.target.value) : undefined}
            className={fieldClass}
          />
          {fetchButton}
        </div>
      </WithError>
    </Row>
  );
}

/// Names the picker last saw for each option value, so a saved choice whose item is not
/// there right now (a closed app) still shows its name rather than the raw stored text.
const LABELS_KEY = "kd.option-labels";
function rememberOptionLabels(scope, options) {
  try {
    const all = JSON.parse(localStorage.getItem(LABELS_KEY) ?? "{}");
    const mine = all[scope] ?? {};
    if (options.every(o => mine[o.value] === o.label)) return;
    for (const o of options) mine[o.value] = o.label;
    all[scope] = mine;
    localStorage.setItem(LABELS_KEY, JSON.stringify(all));
  } catch { /* storage unavailable: raw value shows */ }
}
function rememberedLabel(scope, value) {
  try {
    const name = JSON.parse(localStorage.getItem(LABELS_KEY) ?? "{}")[scope]?.[value];
    if (name && name !== value) return strings.sliceConfig.select_not_available.replace("{name}", name);
  } catch { /* ignore */ }
  return value;
}

function DynamicSelect({ field, value, setValue, def, inputs }) {
  const { id: queryId, args } = normalizeQuery(field.query);
  const pluginId = def?.pluginId;
  const deps = {};
  for (const k of args) deps[k] = inputs?.[k];
  const missingDep = args.find(k => deps[k] == null || deps[k] === "");
  const depsKey = JSON.stringify(args.map(k => deps[k]));

  const [options, setOptions] = useState([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState(null);

  useEffect(() => {
    if (missingDep || !pluginId || !queryId) { setOptions([]); setError(null); return; }
    let cancelled = false;
    setLoading(true); setError(null);
    noQuery()
      .then(res => {
        if (cancelled) return;
        setOptions(Array.isArray(res) ? res.map(normalizeOption) : []);
      })
      .catch(err => { if (!cancelled) { setError(userError(err)); setOptions([]); } })
      .finally(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pluginId, queryId, depsKey, missingDep]);

  // A stored value the live list lacks (the app isn't playing) still reads as one entry:
  // matched to an option by value or by label (the plugin accepts either), else shown by
  // its last-seen name.
  const stored = value == null || value === "" ? "" : String(value);
  const matched = stored && (options.find(o => o.value === stored)
    ?? options.find(o => o.label.toLowerCase() === stored.toLowerCase()));
  const labelKey = `${pluginId}/${queryId}`;
  useEffect(() => { if (options.length) rememberOptionLabels(labelKey, options); }, [options, labelKey]);
  const shown = !stored || matched ? options : [{ value: stored, label: rememberedLabel(labelKey, stored) }, ...options];
  const selected = matched ? matched.value : stored;

  const placeholder = missingDep ? strings.sliceConfig.select_dep_missing.replace("{dep}", missingDep)
    : loading ? strings.sliceConfig.select_loading
    : error ? strings.sliceConfig.select_failed
    : shown.length === 0 ? strings.sliceConfig.select_empty
    : strings.sliceConfig.select_default;

  return (
    <Row label={field.label}>
      <WithError error={error}>
        <div className="flex w-full min-w-0 items-center justify-end gap-2">
          {loading && <KnobLoader size={16} className="text-muted-foreground" />}
          <NativeSelect aria-label={field.label} wrapperClassName={FIELD} className="h-8" value={selected} onValueChange={setValue}
            disabled={!!missingDep || loading} placeholder={placeholder}>
            {shown.map(o => <option key={o.value} value={o.value}>{o.label}</option>)}
          </NativeSelect>
        </div>
      </WithError>
    </Row>
  );
}

/// Installed apps are fetched once (Start Menu scan) and cached for the life
/// of the config window — every "Launch App" slice's app combobox shares
/// the same result instead of re-scanning per instance.
let installedAppsPromise = null;
function loadInstalledApps() {
  if (!installedAppsPromise) {
    installedAppsPromise = api.listInstalledApps()
      .then(json => JSON.parse(json))
      .catch(err => { installedAppsPromise = null; throw err; });
  }
  return installedAppsPromise;
}

/// Combobox of installed apps (Windows built-ins + Start Menu shortcuts),
/// backing the "Launch App" action's `path` field while still allowing manual
/// executable entry.
function ActionCombobox({ field, value, setValue, onCommit, def, inputs }) {
  const [options, setOptions] = useState([]);
  const [loading, setLoading] = useState(
    field.source === "installed_apps" || field.source === "installed-apps" || !!field.query
  );
  const [error, setError] = useState(null);
  const { id: queryId, args } = normalizeQuery(field.query);
  const pluginId = def?.pluginId;
  const deps = {};
  for (const k of args) deps[k] = inputs?.[k];
  const missingDep = args.find(k => deps[k] == null || deps[k] === "");
  const depsKey = JSON.stringify(args.map(k => deps[k]));

  useEffect(() => {
    if (field.source !== "installed_apps" && field.source !== "installed-apps") return;
    let cancelled = false;
    setLoading(true);
    setError(null);
    loadInstalledApps()
      .then(apps => {
        if (cancelled) return;
        setOptions((Array.isArray(apps) ? apps : []).map(normalizeComboboxOption));
      })
      .catch(err => { if (!cancelled) setError(userError(err)); })
      .finally(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
  }, [field.source]);

  useEffect(() => {
    if (!field.query) return;
    if (missingDep || !pluginId || !queryId) {
      setOptions([]);
      setError(null);
      setLoading(false);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    noQuery()
      .then(res => {
        if (cancelled) return;
        setOptions(Array.isArray(res) ? res.map(normalizeComboboxOption) : []);
      })
      .catch(err => {
        if (!cancelled) {
          setError(userError(err));
          setOptions([]);
        }
      })
      .finally(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [field.query, pluginId, queryId, depsKey, missingDep]);

  const normalizedValue = comboboxValue(value);
  const suggestions = normalizedValue.value && !options.some(o => o.value === normalizedValue.value)
    ? [{ value: normalizedValue.value, label: normalizedValue.label }, ...options]
    : options;

  const placeholder = missingDep ? strings.sliceConfig.select_dep_missing.replace("{dep}", missingDep)
    : field.placeholder ?? strings.sliceConfig.combobox_default;
  const emptyLabel = loading ? <span className="inline-flex items-center gap-2"><KnobLoader size={16} /> {strings.sliceConfig.select_loading}</span>
    : error ? strings.sliceConfig.select_failed
    : strings.sliceConfig.select_search_empty;

  return (
    <Row label={field.label}>
      <WithError error={error}>
        <div className={FIELD}>
          <Combobox
            value={normalizedValue}
            onValueChange={setValue}
            onCommit={onCommit}
            options={suggestions}
            placeholder={placeholder}
            emptyLabel={emptyLabel}
            disabled={!!missingDep}
          />
        </div>
      </WithError>
    </Row>
  );
}
