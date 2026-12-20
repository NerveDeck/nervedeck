//! Action execution (slice / dynamic slice dispatch) and the in-memory
//! runtime state plugins report.

use super::*;

// ── Job 1: Action executor ──────────────────────────────────────────────────

/// Dispatch a single action (one slice child) to either the native executor or
/// the WebSocket plugin host. Errors are recorded on the instance and logged
/// but do not bubble to callers — all children of a multi slice must fire even
/// if one fails. Success clears any prior error on the instance.
pub fn dispatch_action(
    action_type: &str,
    inputs: &serde_json::Value,
    instance_id: &str,
    trigger: &str,
    app: &AppHandle,
) {
    dispatch_action_ex(action_type, inputs, instance_id, trigger, None, app)
}

/// Same as `dispatch_action`, but for a DynamicWheel child invoke: carries
/// the plugin-generated `child_id` alongside the wheel's own
/// `action_type`/`instance_id` so the plugin runtime can route the invoke to
/// `onChildPress` instead of the wheel's own `onOpen`. Native actions never
/// appear inside a dynamic wheel (only external plugin `wheel` actions can),
/// but `child_id` is simply ignored by the native path if they ever did.
pub fn dispatch_action_ex(
    action_type: &str,
    inputs: &serde_json::Value,
    instance_id: &str,
    trigger: &str,
    child_id: Option<&str>,
    app: &AppHandle,
) {
    let _ = dispatch_inner(action_type, inputs, instance_id, trigger, child_id, app);
}

/// Longest a workflow waits for an app it opened to come to the front.
const WINDOW_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
/// Pause after a step before the next one, so the target app can react to it
/// (a launcher filtering its results before Enter, a window settling).
const STEP_SETTLE: std::time::Duration = std::time::Duration::from_millis(120);

/// Same as `dispatch_action`, but for a workflow step: a native action has returned, or a
/// plugin has been sent its press. A Stream Deck plugin has no "done": the press is an event,
/// so the step ends when it is delivered. False if the step failed before reaching a plugin.
pub fn dispatch_action_and_wait(
    action_type: &str,
    inputs: &serde_json::Value,
    instance_id: &str,
    trigger: &str,
    app: &AppHandle,
) -> bool {
    match dispatch_inner(action_type, inputs, instance_id, trigger, None, app) {
        Dispatched::Plugin => true,
        Dispatched::Native(ok) => ok,
    }
}

/// Native actions that bring up a window. A launched app takes a while to
/// appear, so the next workflow step waits for it.
fn opens_window(action_type: &str) -> bool {
    matches!(
        action_type,
        "launch" | "windows-settings" | "open-terminal" | "open-path" | "open-explorer" | "launch-shortcut" | "open-url"
    )
}

/// Lower-cased name stem of a launch target (`/Applications/Safari.app` →
/// `safari`, `C:\…\obs64.exe` → `obs64`, `org.gnome.Settings.desktop` → `org.gnome.settings`).
fn launch_stem(inputs: &serde_json::Value) -> Option<String> {
    let path = crate::native_compiler::compile_native("launch", inputs)?.params.into_iter().next()?;
    let name = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next()?.to_ascii_lowercase();
    let stem = [".app", ".exe", ".desktop", ".lnk"]
        .iter()
        .find_map(|ext| name.strip_suffix(ext))
        .unwrap_or(&name)
        .to_owned();
    (!stem.is_empty()).then_some(stem)
}

/// The target window's app and title, what a workflow compares before and after a step.
fn window_key() -> Option<(String, Option<String>)> {
    nervedeck_os::window::target().map(|w| (w.app_id, w.title))
}

/// Block until the app a step just opened is in front: the target window changed from
/// `before`, or its app already is the launched one (`stem`). Gives up after `WINDOW_WAIT`.
/// Driven by the window watcher; where the window can't be read, waits a fixed second instead.
fn wait_for_opened_window(before: Option<(String, Option<String>)>, stem: Option<String>) {
    let Some(before) = before else {
        std::thread::sleep(std::time::Duration::from_secs(1));
        return;
    };
    nervedeck_os::window::wait_for(WINDOW_WAIT, move |w| {
        let app = w.app_id.to_ascii_lowercase();
        let app = app.trim_end_matches(".exe");
        let is_target = stem.as_deref().is_some_and(|stem| !app.is_empty() && (app.contains(stem) || stem.contains(app)));
        is_target || (w.app_id.clone(), w.title.clone()) != before
    });
}

/// Run a workflow (`multi`) in array order, each step awaited. A failed step
/// records its error on its `cid` and the run continues. Blocks the caller.
pub fn run_multi(steps: Vec<SliceCall>, app: &AppHandle) {
    let count = steps.len();
    for (i, s) in steps.into_iter().enumerate() {
        let has_next = i + 1 < count;
        let watch = has_next && opens_window(&s.action_type);
        let before = watch.then(window_key);
        let ok = dispatch_action_and_wait(&s.action_type, &s.inputs, &s.id, &s.trigger, app);
        if !has_next {
            break;
        }
        if let (Some(before), true) = (before, ok) {
            let stem = (s.action_type == "launch").then(|| launch_stem(&s.inputs)).flatten();
            wait_for_opened_window(before, stem);
        }
        if s.action_type != "delay" {
            std::thread::sleep(STEP_SETTLE);
        }
    }
}

/// What `dispatch_inner` did with an action.
enum Dispatched {
    /// Ran natively; whether it succeeded.
    Native(bool),
    /// Sent to a plugin (or failed to, which is recorded on the instance).
    Plugin,
}

fn dispatch_inner(
    action_type: &str,
    inputs: &serde_json::Value,
    instance_id: &str,
    trigger: &str,
    _child_id: Option<&str>,
    app: &AppHandle,
) -> Dispatched {
    let mgr = app.state::<Arc<PluginManager>>();
    // Try native compilation first (nervedeck-actions are no longer in the plugin catalog).
    if let Some(action_def) = native_compiler::compile_native_dial(action_type, trigger, inputs)
        .or_else(|| native_compiler::compile_native(action_type, inputs))
    {
        // A built-in action is done on the way down: it has nothing to release.
        if trigger == "up" {
            return Dispatched::Native(true);
        }
        log::debug!(
            "Executing native action '{action_type}': {} {:?}",
            action_def.executable,
            action_def.params
        );
        return Dispatched::Native(match execute(&action_def) {
            Ok(()) => {
                plugin_host::clear_error(app, instance_id);
                true
            }
            Err(e) => {
                let msg = e.to_string();
                log::error!("Native action '{action_type}' failed: {msg}");
                plugin_host::report_error(app, instance_id, msg);
                false
            }
        });
    }

    let Some(plugin_id) = mgr.plugin_for_action(action_type) else {
        let msg = format!("no plugin found for action '{action_type}'");
        log::error!("{msg}");
        plugin_host::report_error(app, instance_id, msg);
        return Dispatched::Plugin;
    };
    if let Err(e) = mgr.ensure_running(&plugin_id) {
        log::error!("Plugin '{plugin_id}' failed to start: {e}");
        plugin_host::report_error(app, instance_id, e);
        return Dispatched::Plugin;
    }
    let ws = app.state::<Arc<PluginHost>>();
    let request_id = next_request_id();
    // Windows: let the plugin bring a window to the front (Focus App, Switch to Window).
    ws.allow_foreground(&plugin_id);
    let ticks = inputs["ticks"].as_i64().unwrap_or(1);
    let cmd = plugin_host::Cmd::Press { instance_id: instance_id.to_owned(), trigger: trigger.to_owned(), ticks };
    if ws.send_press(&plugin_id, cmd, request_id.clone()) {
        log::debug!("Dispatched action '{action_type}' to plugin '{plugin_id}'");
    } else {
        // Queued until the plugin registers; give a just-spawned one a moment.
        let (ws, app) = (Arc::clone(&ws), app.clone());
        let (instance_id, action_type) = (instance_id.to_owned(), action_type.to_owned());
        std::thread::spawn(move || {
            std::thread::sleep(plugin_host::REGISTER_GRACE);
            if ws.expire_queued(&plugin_id, &request_id) {
                log::error!("Plugin '{plugin_id}' never registered; press of '{action_type}' dropped");
                plugin_host::report_error(&app, &instance_id, "plugin offline".into());
            }
        });
    }
    Dispatched::Plugin
}

/// One plugin/native action a slice resolves to.
#[derive(Debug, PartialEq)]
pub struct SliceCall {
    pub(crate) action_type: String,
    pub(crate) inputs: serde_json::Value,
    /// Instance id the action runs under (the slice, or a multi child's `cid`).
    pub(crate) id: String,
    pub(crate) trigger: String,
}

/// Routing table: which actions a slice fires, with which trigger. Navigational
/// kinds (folder, dynamic_wheel, empty) fire nothing — opening a dynamic wheel
/// is driven by the frontend calling get_dynamic_wheel directly.
pub(crate) fn slice_calls(slice: &serde_json::Value, trigger: &str, value: Option<f64>) -> Vec<SliceCall> {
    let slice_id = slice["id"].as_str().unwrap_or("");
    let kind = &slice["kind"];
    let call = |node: &serde_json::Value, id: &str, trigger: &str| SliceCall {
        action_type: node["action_type"].as_str().unwrap_or("").to_owned(),
        inputs: node["inputs"].clone(),
        id: id.to_owned(),
        trigger: trigger.to_owned(),
    };
    match kind["type"].as_str().unwrap_or("") {
        // A key: `press` (keyDown then keyUp), or `down` / `up` alone.
        "key" => vec![call(kind, slice_id, trigger)],
        // A dial: `left` / `right` carry how many ticks it turned, `press` / `down` / `up` its button.
        "dial" => {
            let mut c = call(kind, slice_id, trigger);
            if matches!(trigger, "left" | "right") {
                if !c.inputs.is_object() {
                    c.inputs = serde_json::json!({});
                }
                c.inputs["ticks"] = serde_json::json!(value.map_or(1, |v| v.max(1.0) as u64));
            }
            vec![c]
        }
        // A multi-action: its keys are pressed in order.
        "multi" => kind["actions"].as_array().into_iter().flatten().map(|c| call(c, c["cid"].as_str().unwrap_or(slice_id), "press")).collect(),
        "folder" | "link" | "dial_slot" | "empty" | "" => vec![],
        other => {
            log::warn!("execute_slice: unknown kind type '{other}' on slice '{slice_id}'");
            vec![]
        }
    }
}

/// Unified deck action dispatch: a deck client sends the root profile id (as
/// `menu_id`) and the pressed slice's id, which may sit inside a folder. The backend looks up the slice in the ProfileStore,
/// determines its kind, and dispatches to the appropriate executor(s).
///
/// `trigger` is `"press"` (`keyDown` then `keyUp`), `"down"`, `"up"`, or `"left"` / `"right"`
/// (a dial, `value` = its ticks).
pub fn execute_slice_impl(
    menu_id: String,
    slice_id: String,
    trigger: String,
    // A dial's tick count (`left` / `right`).
    value: Option<f64>,
    app: AppHandle,
) -> Result<(), String> {
    let slice = find_deck_slice(&app, Some(&menu_id), &slice_id)
        .ok_or_else(|| format!("slice '{slice_id}' not found in deck profile '{menu_id}'"))?;
    run_slice(&slice, &trigger, value, &app)
}

/// Run a slice that is in hand (a deck slice found by id, or one item of a dial slot).
pub fn run_slice(slice: &serde_json::Value, trigger: &str, value: Option<f64>, app: &AppHandle) -> Result<(), String> {
    let app = app.clone();
    let trigger = trigger.to_owned();
    let kind_type = slice["kind"]["type"].as_str().unwrap_or("");
    let is_native_volume = is_native_volume_dial(slice);
    let calls = slice_calls(slice, &trigger, value);
    if kind_type == "multi" {
        let app = app.clone();
        std::thread::spawn(move || run_multi(calls, &app));
    } else {
        for call in calls {
            dispatch_action(&call.action_type, &call.inputs, &call.id, &call.trigger, &app);
        }
    }
    // The built-in "volume" slider is native (no plugin `onOpen`/state push of
    // its own — see the `NATIVE_COMPILERS`/`compile_native` mapping), so
    // nothing else would ever tell the frontend what the ACTUAL applied level
    // is. Read it back and push it as this instance's state, same as an
    // external plugin's onAdjust would, so the DOM slider's thumb reflects the
    // real (OS-rounded) value — on every volume slider, the overlay's included.
    if is_native_volume {
        push_volume_state(&app);
    }

    Ok(())
}

/// Report an arbitrary error for an instance from the frontend. Used for
/// frontend-only failures that never go through `dispatch_action` — currently
/// just a failed `get_dynamic_wheel` for a `dynamic_wheel` slice — so the
/// failure is VISIBLE (error badge on the slice, hub message on hover) instead
/// of silently doing nothing. Reuses the exact same cache + `slice-state`
/// broadcast as every other error path, so the existing click-to-clear
/// convention (and the web deck's equivalent) applies here for free.
#[tauri::command]
pub fn report_instance_error(
    instance_id: String,
    message: String,
    app: AppHandle,
) -> Result<(), String> {
    plugin_host::report_error(&app, &instance_id, message);
    Ok(())
}

// ── Runtime slice state (in-memory; owned by plugins) ───────────────────────

/// Clear an instance's error state without executing anything. Called by the
/// overlay when a normal click lands on an errored slice: the click clears the
/// error (so the next click executes) instead of running the action.
#[tauri::command]
pub fn clear_error(instance_id: String, app: AppHandle) -> Result<(), String> {
    plugin_host::clear_error(&app, &instance_id);
    Ok(())
}

fn walk_overlay_items<'a>(items: &'a serde_json::Value, out: &mut Vec<&'a serde_json::Value>) {
    for item in items.as_array().into_iter().flatten() {
        out.push(item);
        walk_overlay_items(&item["kind"]["items"], out);
    }
}

/// Every overlay profile, read in full (the overlay index holds summaries only).
fn all_overlay_profiles(app: &AppHandle) -> Vec<Arc<serde_json::Value>> {
    let overlay_ids: Vec<String> = app.state::<OverlayStore>().index.lock().unwrap()["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["id"].as_str().map(str::to_owned))
        .collect();
    overlay_ids
        .into_iter()
        .filter_map(|id| crate::cmd_overlay::get_overlay_profile(id, app.clone()).ok())
        .collect()
}

/// The volume sliders found by the last [`push_plugin_instances_from_profiles`], which runs
/// after every deck or overlay profile change. `None` until it first ran.
static VOLUME_IDS: Mutex<Option<Arc<Vec<String>>>> = Mutex::new(None);

pub fn push_plugin_instances_from_profiles(app: &AppHandle) {
    let profiles = app.state::<ProfileStore>().snapshot();
    let mgr = app.state::<Arc<PluginManager>>();
    let ws = app.state::<Arc<PluginHost>>();

    let mut by_plugin: HashMap<String, Vec<Context>> = HashMap::new();

    let mut push_instance =
        |action_id: Option<&str>, instance_id: Option<&str>, node: &serde_json::Value, owner: &serde_json::Value, multi: bool| {
            // The inputs of `node` (the item, or a multi-action's step), the title of `owner`.
            let inputs = &node["inputs"];
            let Some(action_id) = action_id.filter(|v| !v.is_empty()) else {
                return;
            };
            let Some(instance_id) = instance_id.filter(|v| !v.is_empty()) else {
                return;
            };
            let Some(plugin_id) = mgr.plugin_for_action(action_id) else {
                return;
            };
            by_plugin.entry(plugin_id).or_default().push(Context {
                id: instance_id.to_string(),
                action_id: action_id.to_string(),
                settings: inputs.clone(),
                title: owner["label"].as_str().unwrap_or_default().to_owned(),
                show_title: owner["show_title"].as_bool().unwrap_or(true),
                multi,
            });
        };

    let mut slices = Vec::new();
    for profile in profiles["deck_profiles"].as_array().into_iter().flatten() {
        nervedeck_core::deck::walk_slices(&profile["slices"], &mut slices);
    }
    // Overlay items are instances too (keyed by item id), so state a plugin pushes
    // per action reaches them.
    let overlay_profiles = all_overlay_profiles(app);
    for profile in &overlay_profiles {
        walk_overlay_items(&profile["items"], &mut slices);
    }
    let volume: Vec<String> = slices
        .iter()
        .filter(|s| is_native_volume_dial(s))
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect();
    let has_volume = !volume.is_empty();
    *VOLUME_IDS.lock().unwrap() = Some(Arc::new(volume));
    // Built-in volume actions have no plugin to report the level: put it in the state cache now
    // (and so on every change, `push_volume_level`), so every screen reads the same stored state.
    if has_volume {
        let app = app.clone();
        std::thread::spawn(move || push_volume_state(&app));
    }
    // Every placed instance id (items and workflow steps), to drop the state of the rest.
    let mut placed = std::collections::HashSet::new();
    for slice in &slices {
        if let Some(id) = slice["id"].as_str() {
            placed.insert(id.to_owned());
        }
        for key in ["actions", "toggles"] {
            for child in slice["kind"][key].as_array().into_iter().flatten() {
                if let Some(cid) = child["cid"].as_str() {
                    placed.insert(cid.to_owned());
                }
            }
        }
    }
    plugin_host::prune_states(app, &placed);
    for slice in slices {
        let kind = &slice["kind"];
        let kind_type = kind["type"].as_str().unwrap_or("");
        let slice_id = slice["id"].as_str();
        match kind_type {
            "key" | "dial" => {
                push_instance(kind["action_type"].as_str(), slice_id, kind, slice, false);
            }
            "multi" => {
                for child in kind["actions"].as_array().into_iter().flatten() {
                    push_instance(child["action_type"].as_str(), child["cid"].as_str(), child, child, true);
                }
            }
            _ => {}
        }
    }

    for plugin_id in mgr.ids() {
        let mut dedup = HashMap::<String, Context>::new();
        for desc in by_plugin.remove(&plugin_id).unwrap_or_default() {
            dedup.insert(desc.id.clone(), desc);
        }
        let instances: Vec<Context> = dedup.into_values().collect();
        // Lazy lifecycle: a plugin with placed instances runs; one without is
        // stopped by the idle reaper once unused.
        if !instances.is_empty() && !mgr.is_running(&plugin_id) {
            if let Err(e) = mgr.ensure_running(&plugin_id) {
                log::info!("Not starting plugin '{plugin_id}': {e}");
            }
        }
        if !ws.set_instances(&plugin_id, instances.clone()) {
            continue;
        }
        // Tell a connected plugin now; one still starting gets the list when it registers.
        if ws.send(&plugin_id, plugin_host::Cmd::Sync(instances)) {
            log::debug!("Synced instances to plugin '{plugin_id}'");
        }
    }
}

/// Is this deck slice / overlay item a slider bound to the built-in "volume" action, or the
/// built-in Volume dial (it reports the level as its state like the slider, so its title can show it)?
pub fn is_native_volume_dial(slice: &serde_json::Value) -> bool {
    let kind = &slice["kind"];
    kind["type"] == "dial" && kind["action_type"] == "volume-dial"
}

/// Every deck slice id and overlay item id whose `kind` is a slider bound to the
/// built-in "volume" action. They all show the one system volume, so
/// `get_states` seeds them with a live reading (native actions have no plugin
/// `onOpen` of their own to report an initial value) and a change from any of
/// them is pushed to all (`push_volume_state`).
pub fn collect_volume_slice_ids(profiles: &serde_json::Value, overlay_profiles: &[Arc<serde_json::Value>]) -> Vec<String> {
    let mut slices = Vec::new();
    for profile in profiles["deck_profiles"].as_array().into_iter().flatten() {
        nervedeck_core::deck::walk_slices(&profile["slices"], &mut slices);
    }
    for profile in overlay_profiles {
        walk_overlay_items(&profile["items"], &mut slices);
    }
    slices
        .into_iter()
        .filter(|s| is_native_volume_dial(s))
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect()
}

/// The volume sliders of every deck and overlay profile (cached between profile changes).
pub(crate) fn volume_dial_ids(app: &AppHandle) -> Arc<Vec<String>> {
    if let Some(ids) = VOLUME_IDS.lock().unwrap().as_ref() {
        return Arc::clone(ids);
    }
    Arc::new(uncached_volume_dial_ids(app))
}

fn uncached_volume_dial_ids(app: &AppHandle) -> Vec<String> {
    let overlay_profiles = all_overlay_profiles(app);
    let profiles = app.state::<ProfileStore>().snapshot();
    collect_volume_slice_ids(&profiles, &overlay_profiles)
}

/// After a volume slider moved: read the level the OS actually applied and push
/// it to every volume slider, so the deck (and the phone remote) and the overlay
/// all follow, whichever of them was dragged.
pub fn push_volume_state(app: &AppHandle) {
    match get_system_volume() {
        Ok(pct) => push_volume_level(app, pct),
        Err(e) => log::warn!("get_system_volume after adjust failed: {e}"),
    }
}

/// Show `pct` on every volume slider (also `volume_watch`, for a change made outside NerveDeck).
pub fn push_volume_level(app: &AppHandle, pct: f64) {
    let state = format!("{pct:.0}");
    for id in volume_dial_ids(app).iter() {
        plugin_host::set_state(app, id, state.clone());
    }
}

/// Return the in-memory runtime-state cache as a JSON object string:
/// `{ instanceId: { state, error }, ... }`. Nothing is persisted to disk.
///
/// The built-in volume sliders and dials are in it like any plugin's state: the level is put in the
/// cache when profiles load or change and on every volume change (`push_volume_state`).
#[tauri::command]
pub fn get_states(ids: Option<Vec<String>>, app: AppHandle) -> Result<String, String> {
    let wanted = ids.map(|ids| ids.into_iter().collect::<std::collections::HashSet<_>>());
    serde_json::to_string(&states_snapshot(&app, wanted.as_ref())).map_err(|e| e.to_string())
}

/// The runtime states of `ids` (all of them when `None`; a dynamic ring's children
/// `<item>::<child>` come with their item), from the one state cache.
pub fn states_snapshot(
    app: &AppHandle,
    ids: Option<&std::collections::HashSet<String>>,
) -> HashMap<String, plugin_host::SliceRuntime> {
    let wanted = |id: &str| ids.is_none_or(|set| set.contains(id) || id.split_once("::").is_some_and(|(item, _)| set.contains(item)));
    let snapshot: HashMap<String, plugin_host::SliceRuntime> = {
        let cache = app.state::<StateCache>();
        let guard = cache.lock().unwrap();
        guard.iter().filter(|(id, _)| wanted(id)).map(|(id, r)| (id.clone(), r.clone())).collect()
    };

    snapshot
}

#[cfg(test)]
mod routing_tests {
    use super::*;
    use serde_json::json;

    fn calls(kind: serde_json::Value, trigger: &str, value: Option<f64>) -> Vec<SliceCall> {
        slice_calls(&json!({ "id": "s1", "kind": kind }), trigger, value)
    }

    #[test]
    fn a_key_passes_the_trigger_through() {
        for trigger in ["press", "down", "up"] {
            let c = calls(json!({"type": "key", "action_type": "a.b", "inputs": {"k": 1}}), trigger, None);
            assert_eq!(c.len(), 1);
            assert_eq!((c[0].action_type.as_str(), c[0].id.as_str(), c[0].trigger.as_str()), ("a.b", "s1", trigger));
            assert_eq!(c[0].inputs, json!({"k": 1}));
        }
    }

    #[test]
    fn the_old_kinds_are_gone() {
        for ty in ["button", "action", "toggle", "hold", "slider", "dynamic_wheel", "multi-toggle"] {
            assert!(calls(json!({"type": ty, "action_type": "x"}), "press", None).is_empty(), "{ty}");
        }
    }

    #[test]
    fn the_built_in_volume_dial_reports_its_level_as_its_state() {
        assert!(is_native_volume_dial(&json!({"kind": {"type": "dial", "action_type": "volume-dial"}})));
        assert!(!is_native_volume_dial(&json!({"kind": {"type": "dial", "action_type": "other"}})));
        let slot = json!({"deck_profiles": [{"slices": [{"id": "s", "kind": {"type": "dial_slot", "slices": [
            {"id": "v", "kind": {"type": "dial", "action_type": "volume-dial"}}]}}]}]});
        assert_eq!(collect_volume_slice_ids(&slot, &[]), vec!["v".to_owned()]);
    }

    #[test]
    fn volume_dials_come_from_deck_and_overlay() {
        let vol = json!({"type": "dial", "action_type": "volume-dial"});
        let profiles = json!({"deck_profiles": [{"slices": [
            {"id": "d1", "kind": vol},
            {"id": "f", "kind": {"type": "folder", "slices": [{"id": "d2", "kind": vol}]}},
            {"id": "x", "kind": {"type": "dial", "action_type": "other"}},
        ]}]});
        let overlay = vec![Arc::new(json!({"items": [
            {"id": "k1", "kind": vol},
            {"id": "g", "kind": {"type": "folder", "items": [{"id": "k2", "kind": vol}]}},
        ]}))];
        assert_eq!(collect_volume_slice_ids(&profiles, &overlay), ["d1", "d2", "k1", "k2"]);
    }

    #[test]
    fn a_dial_turn_carries_its_ticks_and_the_press_none() {
        let kind = json!({"type": "dial", "action_type": "p.counter", "inputs": {"step": 2}});
        let c = calls(kind.clone(), "left", Some(3.0));
        assert_eq!((c[0].action_type.as_str(), c[0].trigger.as_str()), ("p.counter", "left"));
        assert_eq!(c[0].inputs, json!({"step": 2, "ticks": 3}));
        let c = calls(json!({"type": "dial", "action_type": "p.counter"}), "right", None);
        assert_eq!(c[0].inputs, json!({"ticks": 1}), "no value is one tick; missing inputs become an object");
        let c = calls(kind, "press", None);
        assert_eq!((c[0].trigger.as_str(), c[0].inputs.clone()), ("press", json!({"step": 2})));
    }

    #[test]
    fn a_multi_presses_its_keys_in_order_under_their_cids() {
        let kind = json!({"type": "multi", "actions": [
            {"action_type": "x", "cid": "c1"}, {"action_type": "y"}]});
        let c = calls(kind, "down", None);
        assert_eq!(c.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["c1", "s1"]);
        assert!(c.iter().all(|c| c.trigger == "press"), "a multi-action presses each key, whatever started it");
    }

    #[test]
    fn navigational_and_unknown_kinds_fire_nothing() {
        for ty in ["folder", "link", "dial_slot", "empty", "", "bogus"] {
            assert!(calls(json!({"type": ty, "action_type": "x"}), "press", None).is_empty());
        }
    }
}

#[cfg(test)]
mod workflow_tests {
    use super::*;

    #[test]
    fn launch_stem_strips_folders_and_extensions() {
        let stem = |path: &str| launch_stem(&serde_json::json!({ "path": path }));
        assert_eq!(stem("/Applications/Safari.app/").as_deref(), Some("safari"));
        assert_eq!(stem(r"C:\Program Files\obs-studio\bin\64bit\obs64.exe").as_deref(), Some("obs64"));
        assert_eq!(stem("/usr/share/applications/org.gnome.Settings.desktop").as_deref(), Some("org.gnome.settings"));
        assert_eq!(stem("").as_deref(), None);
    }

    #[test]
    fn launches_wait_for_their_window_and_keys_do_not() {
        assert!(opens_window("launch"));
        assert!(opens_window("open-url"));
        assert!(!opens_window("keybind"));
        assert!(!opens_window("delay"));
    }
}
