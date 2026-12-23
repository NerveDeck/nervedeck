import { KnobLoader } from "@/components/KnobLoader";
import { useEffect, useRef, useState } from "react";
import { Camera, Check, Folder, Globe, Keyboard, Mic, Music, Rocket, Volume2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { CheckboxField } from "@/components/ui/checkbox";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { groupBoxClass } from "@/components/app-ui";
import { Markdown } from "@/components/Markdown";
import { api, listen } from "@/lib/tauri";
import { strings } from "@/lib/i18n";
import { IS_LINUX, IS_MAC } from "@/lib/platform";
import { LEGAL } from "@/legal";
import { overlayApi } from "@/overlay/config/store";
import { KeybindField } from "@/overlay/config/ProfileProperties";
import { PermissionsGroup } from "./SettingsView";
import { PhonePairing } from "./DevicesView";
import { userError } from "@/lib/userError";

const FULL_FLOW = ["welcome", "terms", "permissions", "trigger", "startup", "phone"];
/// Which steps to show. A returning user (tour already done) only sees what is
/// missing: new terms.
function plan(status, returning) {
  if (!returning) return FULL_FLOW;
  return status.terms_ok ? [] : ["terms"];
}

/// A step's title and the line under it. The title takes the focus when its step opens, so a
/// screen reader starts there and Tab goes on into the step.
function StepTitle({ title, children }) {
  const ref = useRef(null);
  useEffect(() => { ref.current?.focus({ preventScroll: true }); }, []);
  return (
    <div className="flex flex-col gap-2">
      <h1 ref={ref} tabIndex={-1} className="text-[30px] font-bold leading-tight outline-none">{title}</h1>
      {children && <p className="max-w-[60ch] text-[15px] leading-relaxed text-muted-foreground">{children}</p>}
    </div>
  );
}

const HELLO_CAPS = [[Rocket, "orange"], [Music, "pink"], [Volume2, "link"], [Camera, "green"], [Folder, "folder"], [Keyboard, "key"], [Globe, "indigo"], [Mic, "workflow"]];
/// The first thing anyone sees: a ring of keycaps fanning out round the NerveDeck knob, on its mat.
function HelloRing() {
  const r = 104;
  return (
    <div aria-hidden className="desk-mat relative flex h-[320px] items-center justify-center overflow-hidden rounded-3xl">
      <KnobLoader size={96} state="idle" />
      {HELLO_CAPS.map(([Glyph, color], i) => {
        const a = (i / HELLO_CAPS.length) * 2 * Math.PI - Math.PI / 2;
        return (
          <span key={color} className="absolute left-1/2 top-1/2 size-0"
            style={{ transform: `translate(${Math.round(Math.cos(a) * r)}px, ${Math.round(Math.sin(a) * r)}px)` }}>
            <span className="cap absolute flex size-14 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-2xl shadow-soft"
              style={{ "--c": `var(--kind-${color})`, animation: "fan-out 420ms var(--ease-out) backwards", animationDelay: `${120 + i * 45}ms`, "--from-x": `${-Math.round(Math.cos(a) * r)}px`, "--from-y": `${-Math.round(Math.sin(a) * r)}px` }}>
              <Glyph className="size-6" />
            </span>
          </span>
        );
      })}
    </div>
  );
}

function TermsStep({ status, onAccept, returning }) {
  const t = strings.firstRun;
  const [agree, setAgree] = useState(false);
  const [busy, setBusy] = useState(false);
  const tabs = [["terms", t.terms_tab_terms], ["privacy", t.terms_tab_privacy], ["notices", t.terms_tab_notices]];
  return (
    <>
      <StepTitle title={t.terms_title}>{returning ? t.terms_changed : t.terms_intro}</StepTitle>
      <Tabs defaultValue="terms" className="flex min-h-0 flex-col gap-3">
        <TabsList className="self-start">
          {tabs.map(([id, label]) => <TabsTrigger key={id} value={id}>{label}</TabsTrigger>)}
        </TabsList>
        {tabs.map(([id]) => (
          <TabsContent key={id} value={id} className={`${groupBoxClass} mt-0 h-[300px] overflow-y-auto p-5 scroll-thin`}>
            <Markdown>{LEGAL[id]}</Markdown>
          </TabsContent>
        ))}
      </Tabs>
      <CheckboxField checked={agree} onCheckedChange={setAgree}>{t.terms_agree}</CheckboxField>
      <div>
        <Button type="button" size="lg" disabled={!agree || busy} onClick={async () => { setBusy(true); await onAccept(status.terms_version); setBusy(false); }}>
          {busy && <KnobLoader size={16} />} {t.continue}
        </Button>
      </div>
    </>
  );
}

function TriggerStep() {
  const t = strings.firstRun;
  const [index, setIndex] = useState(null);
  const [worked, setWorked] = useState(false);
  useEffect(() => { overlayApi.getIndex().then(setIndex).catch(() => {}); }, []);
  useEffect(() => {
    let un = null;
    listen("overlay-opened", () => setWorked(true)).then((f) => { un = f; });
    return () => { if (un) un(); };
  }, []);
  const change = (keybind) => {
    const next = { ...index, global_keybind: keybind };
    setIndex(next);
    overlayApi.saveIndex(next).catch(() => {});
  };
  return (
    <>
      <StepTitle title={t.trigger_title}>{t.trigger_body}</StepTitle>
      <div className={`${groupBoxClass} flex flex-wrap items-center gap-6 p-6`}>
        {/* The knob waits for the press, and lights up when it comes. */}
        <KnobLoader size={88} state={worked ? "success" : "idle"} />
        <div className="flex min-w-64 flex-1 flex-col gap-3">
          {index && <KeybindField keybind={index.global_keybind} onChange={change} />}
          <p role="status" className={"flex items-center gap-2 text-sm font-semibold " + (worked ? "text-success" : "text-muted-foreground")}>
            {worked ? <><Check className="size-4" /> {t.trigger_ok}</> : index?.global_keybind ? t.trigger_try : t.trigger_none}
          </p>
        </div>
      </div>
    </>
  );
}

function StartupStep() {
  const t = strings.firstRun;
  const [on, setOn] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => { api.getAutostart().then(setOn).catch(() => {}); }, []);
  const toggle = async (checked) => {
    setError("");
    try { await api.setAutostart(!!checked); } catch (e) { setError(userError(e)); }
    api.getAutostart().then(setOn).catch(() => {});
  };
  return (
    <>
      <StepTitle title={t.startup_title}>{t.startup_body}</StepTitle>
      <label className={`${groupBoxClass} flex items-center justify-between gap-3 p-4 text-[15px] font-medium`}>
        {t.startup_label} <Switch checked={on} onCheckedChange={toggle} />
      </label>
      {error ? <p role="alert" className="text-xs text-destructive">{error}</p> : null}
    </>
  );
}

/// Full-window first-run flow. The terms step can't be skipped; progress is saved so
/// closing the window resumes where it stopped.
export function FirstRun({ initialStatus, returning, savedStep, persist, onFinish }) {
  const t = strings.firstRun;
  const [steps] = useState(() => plan(initialStatus, returning));
  const [i, setI] = useState(() => Math.max(0, steps.indexOf(savedStep)));

  const skip = (id) => id === "permissions" && !IS_MAC && !IS_LINUX;
  const go = (from) => {
    let n = from + 1;
    while (n < steps.length && skip(steps[n])) n++;
    if (n >= steps.length) return onFinish();
    setI(n);
    if (!returning) persist({ first_run_step: steps[n] });
  };
  // Resuming onto a step that doesn't apply here.
  useEffect(() => { if (skip(steps[i])) go(i); }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const id = steps[i];
  const acceptTerms = async (version) => {
    await persist({ terms_accepted: { version, at: Date.now() } });
    await api.startAfterTerms();
    go(i);
  };
  const next = () => go(i);

  return (
    <div className="flex min-h-0 flex-1 overflow-hidden">
      {!returning && (
        <nav aria-label={t.steps_label} className="hidden w-64 shrink-0 flex-col p-4 pt-10 md:flex">
          <span className="mb-2 px-3 text-xs font-semibold text-muted-foreground">{t.step_of.replace("{n}", i + 1).replace("{total}", steps.length)}</span>
          <ol className="flex flex-col gap-1">
            {steps.map((s, n) => (
              <li key={s} aria-current={n === i ? "step" : undefined}
                className={"flex min-h-11 items-center gap-3 rounded-xl px-3 py-2 text-sm " + (n === i ? "bg-card font-semibold text-foreground shadow-soft" : "font-medium text-muted-foreground")}>
                <span className={"flex size-6 shrink-0 items-center justify-center rounded-[7px] text-xs font-bold " + (n < i ? "cap [--c:var(--kind-green)]" : n === i ? "btn-brand" : "cap [--c:var(--muted-foreground)]")}>
                  {n < i ? <Check aria-label={t.step_done} className="size-3.5" /> : n + 1}
                </span>
                {t[`${s}_title`]}
              </li>
            ))}
          </ol>
        </nav>
      )}
      <main className="flex min-w-0 flex-1 overflow-y-auto p-8 scroll-thin md:p-12">
      <div key={id} className="m-auto flex w-full max-w-[640px] animate-rise-in flex-col gap-6">
        {id === "welcome" && <><HelloRing /><StepTitle title={t.welcome_title}>{t.welcome_body}</StepTitle></>}
        {id === "terms" && <TermsStep status={initialStatus} onAccept={acceptTerms} returning={returning} />}
        {id === "permissions" && <><StepTitle title={t.permissions_title}>{t.permissions_body}</StepTitle><PermissionsGroup /></>}
        {id === "trigger" && <TriggerStep />}
        {id === "startup" && <StartupStep />}
        {id === "phone" && <><StepTitle title={t.phone_title}>{t.phone_body}</StepTitle><PhonePairing /></>}
        {/* terms has its own button; the rest share Continue */}
        {id !== "terms" && (
          <div className="flex gap-2">
            <Button type="button" size="lg" onClick={next}>{i === steps.length - 1 ? t.finish : t.continue}</Button>
            {id === "phone" && <Button type="button" size="lg" variant="ghost" onClick={next}>{t.later}</Button>}
          </div>
        )}
      </div>
      </main>
    </div>
  );
}
