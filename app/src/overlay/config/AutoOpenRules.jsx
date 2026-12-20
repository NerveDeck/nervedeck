// The profile's auto-open conditions:
// app, window title and, for the overlay, the pointer's screen area and the selected text, plus any
// signal a plugin reports (the file types selected in Explorer, a timeline's type…); each can be
// negated, and two or more combine with all / any. Rule format: lib/autoOpen.js.
import { useEffect, useRef, useState } from "react";
import { Plus, ScanSearch, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { MultiSelect } from "@/components/ui/multi-select";
import { api, listen } from "@/lib/tauri";
import { strings } from "@/lib/i18n";
import { choiceOf, isRegex, newCondition, normalizeRule, SCREEN_PRESETS, screenPreset, storeRule } from "@/lib/autoOpen";
import { cn } from "@/lib/utils";
import { FormSection, InfoHint, NumberField, Row } from "./form";
import { PopupChoice } from "./ProfileProperties";

/// `/regex/` errors from the matcher's own engine (JS RegExp accepts patterns it rejects).
function usePatternError(value) {
  const [error, setError] = useState(null);
  useEffect(() => {
    if (!isRegex(value)) { setError(null); return; }
    let live = true;
    const t = setTimeout(() => {
      api.checkMatchPattern(value.trim()).then((e) => { if (live) setError(e ?? null); }).catch(() => {});
    }, 250);
    return () => { live = false; clearTimeout(t); };
  }, [value]);
  return error;
}

/// "Pick from running apps": the next window the user switches to is recorded.
function useDetect(onApp) {
  const [detecting, setDetecting] = useState(null);
  const cancel = useRef(null);
  const start = (i) => {
    if (detecting !== null) { cancel.current?.(); return; }
    setDetecting(i);
    let cancelled = false;
    const onBlur = async () => {
      window.removeEventListener("blur", onBlur);
      await new Promise((r) => setTimeout(r, 150));
      if (cancelled) return;
      try {
        const app = await api.foregroundApp();
        if (app) onApp(i, app);
      } catch (e) {
        console.warn(e);
      }
      setDetecting(null);
    };
    cancel.current = () => { cancelled = true; window.removeEventListener("blur", onBlur); setDetecting(null); };
    window.addEventListener("blur", onBlur);
  };
  useEffect(() => () => cancel.current?.(), []);
  return [detecting, start];
}

/// The Value row: the text to match (and, for an app, pick from the next app focused).
function TextCondition({ cond, onChange, detecting, onDetect }) {
  const t = strings.overlay;
  const w = strings.wheelEditor;
  const error = usePatternError(cond.value);
  return (
    <>
      <Row label={t.rule_value}>
        <Input
          className={cn("h-8 w-full max-w-56 text-sm", detecting && "italic", error && "border-destructive")}
          aria-label={t.rule_value}
          aria-invalid={!!error}
          placeholder={detecting ? w.detecting_placeholder : t[`rule_${cond.kind}_placeholder`] ?? t.rule_title_placeholder}
          value={detecting ? "" : (cond.value ?? "")}
          readOnly={detecting}
          spellCheck={false}
          onChange={(e) => onChange({ value: e.target.value })}
        />
        {cond.kind === "app" && (
          <Button variant="ghost" size="icon" className="size-8 shrink-0" onClick={onDetect} aria-pressed={detecting}
            title={detecting ? w.cancel_detect : w.start_detect}
            aria-label={detecting ? w.cancel_detect : w.start_detect}>
            {detecting ? <X /> : <ScanSearch />}
          </Button>
        )}
      </Row>
      {error && <p className="text-xs text-destructive">{t.rule_bad_pattern.replace("{error}", error)}</p>}
    </>
  );
}

/// The signals a rule can test, kept current as plugins come and go.
function useSignals() {
  const [list, setList] = useState([]);
  useEffect(() => {
    let live = true;
    const load = () => api.listSignals().then((l) => { if (live) setList(l); }).catch(() => {});
    load();
    const un = listen("signals-changed", load);
    return () => { live = false; un.then((f) => f()); };
  }, []);
  return list;
}

/// A signal condition's value: pick from the options of an enum signal, type for text, a number
/// with a comparison, or yes / no.
function SignalCondition({ cond, decl, onChange, detecting, onDetect }) {
  const t = strings.overlay;
  if (!decl) return <p className="text-xs text-muted-foreground">{t.rule_signal_missing.replace("{id}", cond.signal)}</p>;
  if (decl.kind === "enum") {
    return (
      <>
        <Row label={t.rule_value}>
          <MultiSelect label={t.rule_value} className="max-w-56" options={decl.options} value={Array.isArray(cond.value) ? cond.value : []}
            onChange={(value) => onChange({ value })} placeholder={t.rule_choose}
            searchPlaceholder={t.rule_search} emptyLabel={t.rule_no_match} clearLabel={t.rule_clear} />
        </Row>
      </>
    );
  }
  if (decl.kind === "bool") {
    return (
      <>
        <Row label={t.rule_value}>
          <PopupChoice label={t.rule_value} value={String(cond.value === true)} onChange={(v) => onChange({ value: v === "true" })}
            options={[["true", t.rule_yes], ["false", t.rule_no]]} />
        </Row>
      </>
    );
  }
  if (decl.kind === "number") {
    return (
      <>
        <Row label={t.rule_value}>
          <PopupChoice label={t.rule_value} value={cond.op ?? "eq"} onChange={(op) => onChange({ op })}
            options={[["eq", "="], ["gt", ">"], ["lt", "<"]]} />
          <Input className="h-8 w-24 text-sm" type="number" aria-label={t.rule_value} value={cond.value ?? ""}
            onChange={(e) => onChange({ value: e.target.value === "" ? "" : Number(e.target.value) })} />
        </Row>
      </>
    );
  }
  return (
    <>
      <TextCondition cond={cond} onChange={onChange} detecting={detecting} onDetect={onDetect} />
      {nowLine}
    </>
  );
}

const pct = (v) => Math.round((v ?? 0) * 100);


/// The Area row (a preset or Custom…), then one row per edge for a custom area.
function ScreenCondition({ cond, onChange }) {
  const t = strings.overlay;
  const preset = screenPreset(cond);
  const options = [...Object.keys(SCREEN_PRESETS), "custom"].map((k) => [k, t[`rule_area_${k}`]]);
  return (
    <>
      <Row label={t.rule_area}>
        <PopupChoice label={t.rule_area} value={preset} options={options}
          onChange={(k) => { if (k !== "custom") onChange(SCREEN_PRESETS[k]); else onChange({ x0: 0.1, y0: 0.1, x1: 0.9, y1: 0.9 }); }} />
      </Row>
      {preset === "custom" && [["x0", t.rule_area_from_left], ["y0", t.rule_area_from_top], ["x1", t.rule_area_to_left], ["y1", t.rule_area_to_top]].map(([k, label]) => (
        <Row key={k} label={label}>
          <NumberField min={0} max={100} label={label} value={pct(cond[k])} className="w-16"
            onChange={(n) => onChange({ [k]: Math.min(100, Math.max(0, n)) / 100 })} />
        </Row>
      ))}
    </>
  );
}

/// `screenArea`: offer the overlay-only conditions (pointer area); the deck has no pointer.
export function AutoOpenRules({ rule: stored, onChange, screenArea, title }) {
  const t = strings.overlay;
  const rule = normalizeRule(stored);
  const save = (next) => onChange(storeRule(next));
  const update = (i, patch) => save({ ...rule, conditions: rule.conditions.map((c, j) => (j === i ? { ...c, ...patch } : c)) });
  const [detecting, detect] = useDetect((i, app) => update(i, { value: app }));
  const signals = useSignals();
  const declOf = (id) => signals.find((d) => d.id === id);
  // The OS's own signals have their own kinds (app, title); a plugin's are listed by name.
  const offered = signals.filter((d) => !d.id.startsWith("core.") || d.id === "core.window.state");
  const used = rule.conditions.filter((c) => c.kind === "signal" && !offered.some((d) => d.id === c.signal)).map((c) => ({ id: c.signal, label: c.signal }));
  const nameOf = (d) => d.label;
  const kinds = screenArea ? ["app", "title", "screen"] : ["app", "title"];
  // Kind and negation in one pop-up keeps a condition to one line in the narrow inspector.
  const kindOptions = [
    ...kinds.flatMap((k) => [[k, t[`rule_${k}_is`]], [`${k}!`, t[`rule_${k}_not`]]]),
    ...[...offered, ...used].flatMap((d) => [
      [`signal:${d.id}`, t.rule_signal_is.replace("{name}", nameOf(d))],
      [`signal:${d.id}!`, t.rule_signal_not.replace("{name}", nameOf(d))],
    ]),
  ];
  const setKind = (i, choice) => {
    const negated = choice.endsWith("!");
    const bare = negated ? choice.slice(0, -1) : choice;
    const cur = rule.conditions[i];
    let next;
    if (bare.startsWith("signal:")) {
      const id = bare.slice("signal:".length);
      next = cur.kind === "signal" && cur.signal === id ? { ...cur } : newCondition("signal", id);
      if (next.value === "" && declOf(id)?.kind === "enum") next.value = [];
      if (next.value === "" && declOf(id)?.kind === "bool") next.value = true;
    } else {
      const base = cur.kind === bare ? cur : bare === "screen" ? newCondition("screen") : { kind: bare, value: ["screen", "signal"].includes(cur.kind) || Array.isArray(cur.value) ? "" : cur.value };
      next = { ...base, kind: bare };
    }
    if (negated) next.not = true; else delete next.not;
    save({ ...rule, conditions: rule.conditions.map((c, j) => (j === i ? next : c)) });
  };
  const remove = (i) => save({ ...rule, conditions: rule.conditions.filter((_, j) => j !== i) });
  const add = () => save({ ...rule, conditions: [...rule.conditions, newCondition(rule.conditions.some((c) => c.kind === "app") ? "title" : "app")] });

  const header = <span className="flex items-center gap-1">{title}<InfoHint hint={screenArea ? t.rule_hint_overlay : t.rule_hint_deck} /></span>;

  // Each condition is its own group (Condition, then Value or Area) with its remove button;
  // Match joins two or more; Add condition sits under the groups, centered.
  return (
    <div className="flex flex-col gap-2">
      {rule.conditions.length === 0 ? (
        <FormSection header={header}>
          <p className="text-xs text-muted-foreground">{t.rule_none}</p>
        </FormSection>
      ) : rule.conditions.map((c, i) => (
        <FormSection key={i} header={i === 0 ? header : undefined}>
          <div className="flex p-0!">
            <div className="flex min-w-0 flex-1 flex-col divide-y divide-border *:px-3.5 *:py-2">
            <Row label={t.rule_kind}>
              <PopupChoice label={t.rule_kind} value={choiceOf(c)} options={kindOptions} onChange={(v) => setKind(i, v)} />
            </Row>
            {c.kind === "screen"
              ? <ScreenCondition cond={c} onChange={(patch) => update(i, patch)} />
              : c.kind === "signal"
              ? <SignalCondition cond={c} decl={declOf(c.signal)} onChange={(patch) => update(i, patch)} detecting={detecting === i} onDetect={() => detect(i)} />
              : <TextCondition cond={c} onChange={(patch) => update(i, patch)} detecting={detecting === i} onDetect={() => detect(i)} />}
            </div>
            <div className="flex w-11 shrink-0 items-center justify-center border-l border-border">
              <Button variant="ghost" size="icon" className="size-8" onClick={() => remove(i)} title={t.rule_remove} aria-label={t.rule_remove}>
                <X />
              </Button>
            </div>
          </div>
        </FormSection>
      ))}
      {rule.conditions.length > 1 && (
        <FormSection>
          <Row label={t.rule_combine}>
            <PopupChoice label={t.rule_combine} value={rule.combine} onChange={(v) => save({ ...rule, combine: v })}
              options={[["all", t.rule_all], ["any", t.rule_any]]} />
          </Row>
        </FormSection>
      )}
      <div className="flex justify-center">
        <Button variant="outline" size="sm" className="gap-1.5" onClick={add}>
          <Plus />{t.rule_add}
        </Button>
      </div>
    </div>
  );
}
