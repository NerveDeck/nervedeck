// The scenarios of run.mjs with the canvas of the window GPUI draws.
import assert from "node:assert/strict";
import { BACK, actionId, fakeDial } from "./real.mjs";

const key = (label, icon, more = {}) => ({ id: label, label, icon, kind: { type: "key", plugin: "nervedeck-actions", action_type: "run", inputs: {} }, ...more });
const folder = (label, icon, ...slices) => ({ id: label, label, icon, kind: { type: "folder", slices: [{ ...BACK, id: `${label}-back` }, ...slices] } });
const level = (label, icon) => ({ id: label, label, icon, kind: { type: "dial", plugin: "oa-com-example-dial", action_type: actionId("oa-com-example-dial", "level"), inputs: {}, min: 0, max: 100, unit: "%" } });
const slot = (id, layout, ...slices) => ({ id, label: "", kind: { type: "dial_slot", layout, slices } });
const EMPTY = { id: "", kind: { type: "empty" } };
/// A picture without a title takes the whole key.
const PICTURE = key("Picture", "imports/red.svg", { show_title: false });

const row = (n, what) => Array(n).fill(what);
const LAYOUTS = [
  { id: "plus", label: "Plus", matrix: [row(4, "key"), row(4, "key"), row(4, "strip"), row(4, "dial")], strip: { w: 800, h: 100 } },
  { id: "mixer", label: "Mixer", matrix: [row(6, "dial"), row(6, "key"), ["key", "key", "", "", "key", "key"], row(3, "key")] },
];
const DIALS = [
  slot("sound", "single", level("Volume", "volume-2")), slot("lamps", "stack", level("Desk", "lamp-desk"), level("Wall", "lamp"), level("Floor", "sun")),
  slot("tracks", "wheel", key("Play", "play"), key("Next", "skip-forward"), key("Back", "skip-back")), slot("move", "trigger", key("Left", "arrow-left"), key("Home", "house"), key("Right", "arrow-right")),
];
const KEYS = [
  key("Go live", "radio"), key("Mute mic", "mic-off"), folder("Scenes", "layout-grid", key("Game", "gamepad-2"), key("Talk", "message-circle"), PICTURE), PICTURE, key("Play", "play"),
  { id: "to", label: "Coding", icon: "square-terminal", kind: { type: "link", profile_id: "ring" } }, key("Screenshot", "camera"), key("Titled", "imports/red.svg"),
];

export function profiles({ write, plugin }) {
  fakeDial(plugin);
  plugin("com.example.deck", "Fake Deck", { Devices: { Layouts: LAYOUTS } });
  write("icons/imports/red.svg", '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#e11"/></svg>');
  const profile = (id, name, icon, type, slices) => ({ id, name, icon, type, show_labels: true, slices });
  write("deck_profiles.json", [
    profile("grid", "Everyday", "layout-dashboard", "grid", KEYS),
    profile("ring", "Quick actions", "sparkles", "radial", [...KEYS.slice(0, 5), EMPTY, level("Volume", "volume-2")]),
    profile("plus", "Streaming", "radio", "oa-com-example-deck:plus", [...KEYS, ...DIALS]),
    profile("mixer", "Mixer", "sliders-vertical", "oa-com-example-deck:mixer", [...KEYS, ...row(5, EMPTY), ...DIALS]),
  ]);
}

const DOWN = "key 108", ENTER = "key 28", ESC = "key 1", RIGHT = "key 106";

/// Every layout, a folder and two dials that are open.
const looks = (appearance) => ({
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup({ write, settings, ...rest }) {
    settings({ appearance });
    profiles({ write, ...rest });
  },
  async steps(t) {
    await t.menu.next("attach");
    await t.dial.next("willAppear", 1).catch(() => {});
    const red = (colours) => colours["238,17,17"] > 100;
    t.open();
    t.poke("move 120 700"); // away from everything
    await t.shows("grid", red);
    t.poke(`click 120 260 ${DOWN}`);
    await t.shows("ring", red);
    t.poke(DOWN);
    await t.shows("plus", red);
    // Its second dial, by the dial itself, and its folder.
    t.poke(`click 682 749 ${ENTER}`);
    await t.shows("stack", (colours) => !red(colours));
    t.poke(`${ESC} click 830 280 ${ENTER} ${RIGHT}`);
    await t.shows("folder", red);
    t.poke(`click 120 432 ${DOWN}`);
    await t.shows("mixer", red);
    assert.ok(!/ can't be (shown|read)/.test(t.log()), "something couldn't be drawn");
  },
});

export const canvas = { canvas_dark: looks("dark"), canvas_light: looks("light") };
