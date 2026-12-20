import { KnobLoader } from "@/components/KnobLoader";
import { useEffect, useState } from "react";
import { Check } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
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

function TermsStep({ status, onAccept, returning }) {
  const t = strings.firstRun;
  const [tab, setTab] = useState("terms");
  const [agree, setAgree] = useState(false);
  const [busy, setBusy] = useState(false);
  const tabs = [["terms", t.terms_tab_terms], ["privacy", t.terms_tab_privacy], ["notices", t.terms_tab_notices]];
  return (
    <>
      <h1 className="text-[22px] font-semibold leading-[26px]">{t.terms_title}</h1>
      <p className="text-sm text-muted-foreground">{returning ? t.terms_changed : t.terms_intro}</p>
      <div className="flex gap-1">
        {tabs.map(([id, label]) => (
          <Button key={id} type="button" size="sm" variant={tab === id ? "default" : "outline"} onClick={() => setTab(id)}>{label}</Button>
        ))}
      </div>
      <div className="min-h-72 flex-1 overflow-y-auto rounded-lg bg-card border p-4 scroll-thin">
        <Markdown>{LEGAL[tab]}</Markdown>
      </div>
      <label className="flex cursor-pointer items-center gap-2 text-sm">
        <input type="checkbox" checked={agree} onChange={(e) => setAgree(e.target.checked)} />
        {t.terms_agree}
      </label>
      <div>
        <Button type="button" disabled={!agree || busy} onClick={async () => { setBusy(true); await onAccept(status.terms_version); setBusy(false); }}>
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
      <h1 className="text-[22px] font-semibold leading-[26px]">{t.trigger_title}</h1>
      <p className="text-sm text-muted-foreground">{t.trigger_body}</p>
      {index && <KeybindField keybind={index.global_keybind} onChange={change} />}
      <p className={"flex items-center gap-2 text-sm font-medium " + (worked ? "text-success" : "text-muted-foreground")}>
        {worked ? <><Check className="size-4" /> {t.trigger_ok}</> : t.trigger_try}
      </p>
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
      <h1 className="text-[22px] font-semibold leading-[26px]">{t.startup_title}</h1>
      <p className="text-sm text-muted-foreground">{t.startup_body}</p>
      <label className="flex items-center gap-3 text-sm">
        <Switch checked={on} onCheckedChange={toggle} /> {t.startup_label}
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
        <nav aria-label="Setup steps" className="hidden w-64 shrink-0 flex-col gap-1 border-r border-border bg-card/40 p-6 md:flex">
          <span className="mb-3 text-xs text-muted-foreground">{t.step_of.replace("{n}", i + 1).replace("{total}", steps.length)}</span>
          {steps.map((s, n) => (
            <div key={s} aria-current={n === i ? "step" : undefined}
              className={"flex items-center gap-3 rounded-lg px-3 py-2 text-sm " + (n === i ? "bg-accent font-medium text-foreground" : "text-muted-foreground")}>
              <span className="flex size-5 shrink-0 items-center justify-center rounded-full border border-border text-xs">
                {n < i ? <Check className="size-3" /> : n + 1}
              </span>
              {t[`${s}_title`]}
            </div>
          ))}
        </nav>
      )}
      <div className="flex min-w-0 flex-1 overflow-y-auto p-8 md:p-12">
      <div key={id} className="mx-auto flex min-h-full w-full max-w-3xl animate-fade-in flex-col justify-center gap-5">
        {id === "welcome" && <><h1 className="text-[22px] font-semibold leading-[26px]">{t.welcome_title}</h1><p className="text-sm text-muted-foreground">{t.welcome_body}</p></>}
        {id === "terms" && <TermsStep status={initialStatus} onAccept={acceptTerms} returning={returning} />}
        {id === "permissions" && <><h1 className="text-[22px] font-semibold leading-[26px]">{t.permissions_title}</h1><p className="text-sm text-muted-foreground">{t.permissions_body}</p><PermissionsGroup /></>}
        {id === "trigger" && <TriggerStep />}
        {id === "startup" && <StartupStep />}
        {id === "phone" && <><h1 className="text-[22px] font-semibold leading-[26px]">{t.phone_title}</h1><p className="text-sm text-muted-foreground">{t.phone_body}</p><div className="rounded-xl border border-border"><PhonePairing /></div></>}
        {/* terms has its own button; the rest share Continue */}
        {id !== "terms" && (
          <div className="flex gap-2">
            <Button type="button" onClick={next}>{i === steps.length - 1 ? t.finish : t.continue}</Button>
            {id === "phone" && <Button type="button" variant="ghost" onClick={next}>{t.later}</Button>}
          </div>
        )}
      </div>
      </div>
    </div>
  );
}
