// The scenario of run.mjs with the settings of what is selected, in the window GPUI draws.
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { BACK } from "./real.mjs";
import { filled, LAYOUTS } from "./canvas.mjs";

const RED = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#e11"/></svg>';
const OWN = "nervedeck-actions";
const key = (id, icon, action_type, inputs, more = {}) => ({ id, label: id, icon, kind: { type: "key", plugin: OWN, action_type, inputs, ...more } });
const step = (cid, action_type, inputs = {}) => ({ cid, action_type, inputs });

const SLICES = [
  key("Say", "square-terminal", "run", { command: "echo" }), key("Keys", "keyboard", "keybind", { preset: "ctrl c" }), key("App", "rocket", "launch", {}),
  { id: "Morning", label: "Morning", icon: "sun", kind: { type: "multi", actions: [step("one", "lock"), step("two", "delay", { ms: "500" })] } },
  { id: "Scenes", label: "Scenes", icon: "layout-grid", kind: { type: "folder", slices: [{ ...BACK, id: "scenes-back" }, key("Game", "gamepad-2", "lock", {})] } },
  { id: "To", label: "To", icon: "link", kind: { type: "link", profile_id: "" } }, { id: "", kind: { type: "empty" } }, { id: "", kind: { type: "empty" } },
  { id: "sound", label: "", kind: { type: "dial_slot", layout: "single", slices: [{ id: "Volume", label: "Volume", icon: "volume-2", kind: { type: "dial", plugin: OWN, action_type: "volume-dial", inputs: { step: "2" }, min: 0, max: 100, unit: "%" } }] } },
];

const SAY = "371 333", KEYS = "530 333", APP = "689 333", MULTI = "848 333", DIAL = "379 749", TITLE = "1120 257";
const DOWN = "key 108", ENTER = "key 28", ABC = "key 30 key 48 key 46", CUSTOM = "key 46 key 22 key 31 key 20 key 24 key 50";

export const inspector = {
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  quits: true,
  setup({ dir, write, settings, plugin }) {
    settings({ appearance: "dark" });
    mkdirSync(`${dir}/xdg/data/applications`, { recursive: true });
    writeFileSync(`${dir}/red.svg`, RED);
    writeFileSync(`${dir}/xdg/data/applications/abc.desktop`, `[Desktop Entry]\nType=Application\nName=Abc Studio\nExec=/usr/bin/true\nPath=/opt\nIcon=${dir}/red.svg\n`);
    plugin("com.example.deck", "Fake Deck", { Devices: { Layouts: LAYOUTS } });
    const profile = (id, name, slices) => ({ id, name, icon: "radio", type: "oa-com-example-deck:plus", show_labels: true, slices });
    write("icons/imports/red.svg", RED);
    const ring = { ...profile("ring", "Quick actions", [{ id: "red", label: "Red", icon: "imports/red.svg", kind: { type: "link", profile_id: "" } }]), type: "radial" };
    write("deck_profiles.json", [ring, profile("all", "Everything", SLICES), profile("other", "Studio", [])]);
  },
  async steps(t) {
    const red = (colours) => colours["238,17,17"] > 100, any = () => true;
    const all = () => t.json("deck_profiles.json")[1].slices;
    const saved = (what, test) => t.until(what, () => { try { return test(all()); } catch { return false; } });
    await t.menu.next("attach");
    t.open();
    t.poke("move 120 700");
    await t.shows("ring", red);
    const before = all();

    // To look at each of them saves nothing.
    t.poke("click 120 347 move 120 700 wait 300");
    for (const [name, at] of Object.entries({ keys: KEYS, app: APP, multi: MULTI, folder: "371 492", link: "530 492", dial: DIAL, command: SAY })) {
      t.poke(`click ${at} move 120 700 wait 200`);
      await t.shows(name, any);
    }
    assert.deepEqual(filled(all()), filled(before));

    // A title, with something else picked before it was sent. It is one step back.
    t.poke(`click ${TITLE} key ctrl+30 ${ABC} click ${KEYS}`);
    await saved("the title", (now) => now[0].label === "abc");
    t.poke("key ctrl+44");
    await saved("the title from before", (now) => now[0].label === "Say");
    assert.deepEqual(filled(all()), filled(before));

    // Another shortcut, recorded: Shift and 2 are two keys, whatever they type, and Undo does nothing now.
    t.poke(`click ${KEYS} click 1120 332 wait 300`);
    await t.shows("presets", any);
    t.poke(`${CUSTOM} wait 300 ${DOWN} ${ENTER}`);
    await saved("the field for one's own", (now) => now[1].kind.inputs.preset === "__custom__");
    // The keys that start it can be recorded too. Letting go of one doesn't start it again.
    t.poke("key 15 key 28 wait 100 key 57 wait 100 key 48 wait 200");
    await saved("the space bar, started with the keyboard", (now) => now[1].kind.inputs.keys === "space");
    t.poke("click 1120 408 wait 100 key 28 wait 100 key 48 wait 200");
    await saved("the enter key", (now) => now[1].kind.inputs.keys === "enter");
    t.poke("click 1120 408 wait 100");
    await t.shows("recording", any);
    t.poke("key shift+3");
    await saved("the shortcut", (now) => now[1].kind.inputs.keys === "shift 2");
    t.poke("click 1120 408 wait 100 key ctrl+44");
    await saved("another shortcut", (now) => now[1].kind.inputs.keys === "ctrl z");
    await t.shows("recorded", any);

    // An app brings its icon and the folder it starts in.
    t.poke(`click ${APP} click 1120 333 ${ABC} wait 600`);
    await t.shows("apps", any);
    t.poke(`${DOWN} ${ENTER}`);
    await saved("the app's icon", (now) => now[2].kind.inputs.auto_icon);
    const { icon, kind } = all()[2];
    assert.deepEqual([kind.inputs.path.label, kind.inputs.cwd, kind.inputs.auto_icon], ["Abc Studio", "/opt", icon]);
    await t.shows("app_chosen", red);

    // The second step goes up, and there is a third.
    t.poke(`click ${MULTI} click 1060 393 wait 200 click 1203 393`);
    await saved("the steps to change places", (now) => now[3].kind.actions.map((step) => step.cid).join() === "two,one");
    t.poke("click 1033 425");
    await saved("another step", (now) => now[3].kind.actions[2]?.action_type === "keybind");
    await t.shows("steps", any);

    // The dial's action is one of several then.
    t.poke(`click ${DIAL} click 1079 253`);
    await saved("a stack", (now) => now[8].kind.layout === "stack" && now[8].kind.slices[0].id === "Volume");
    await t.shows("stack", any);
    t.poke("click 1199 470");
    await t.shows("inside", any);

    // What was typed last, with the window closed at once, and with the app ended.
    t.poke(`key 1 click ${SAY} click ${TITLE} key ctrl+30 ${ABC} click 1252 137`);
    await saved("the last word", (now) => now[0].label === "abc");
    t.open();
    await t.shows("again", red);
    t.poke(`click 120 347 wait 300 click ${SAY} click ${TITLE} key ctrl+30 key 48`);
    t.tray("Quit");
    await t.until("the app to end", () => t.apps().length === 0);
    assert.equal(all()[0].label, "b");
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};
