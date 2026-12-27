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
export const LAYOUTS = [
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
    t.poke(`click 533 749 ${ENTER}`);
    await t.shows("stack", (colours) => !red(colours));
    t.poke(`${ESC} click 689 333 ${ENTER} ${RIGHT}`);
    await t.shows("folder", red);
    t.poke(`click 120 432 ${DOWN}`);
    await t.shows("mixer", red);
    assert.ok(!/ can't be (shown|read)/.test(t.log()), "something couldn't be drawn");
  },
});

/// What is on the cells of a profile, a folder or a dial, all the way down. The empty ones say nothing.
export const filled = (slices) => Object.fromEntries(slices.flatMap((cell, n) => {
  if (cell.kind.type === "empty") return [];
  return [[n, cell.kind.slices ? { ...cell, kind: { ...cell.kind, slices: filled(cell.kind.slices) } } : cell]];
}));

const KEPT = "plugin-data/oa-com-example-dial/plugin-settings.json";

/// Tiles are moved with the mouse and with the keyboard; the file has the same ones after it, elsewhere.
const canvas_edit = {
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup({ write, settings, ...rest }) {
    settings({ appearance: "dark" });
    profiles({ write, ...rest });
    write(KEPT, { instances: { Volume: { channel: 7 } } });
  },
  async steps(t) {
    await t.menu.next("attach");
    const red = (colours) => colours["238,17,17"] > 100;
    const all = () => t.json("deck_profiles.json");
    const cells = () => filled(all()[2].slices);
    const saved = (what, test) => t.until(what, () => { try { return test(cells()); } catch { return false; } });
    const before = all();
    const was = filled(before[2].slices);
    t.open();
    t.poke("move 120 700");
    await t.shows("first", red);
    t.poke("click 120 432 move 120 700");
    await t.shows("plus", red);

    // The first key onto the seventh.
    const drag = t.poking("move 371 333 down left move 410 360 move 550 420 move 700 505 wait 2500 up left");
    await t.sleep(300);
    await t.shows("dragged", red);
    await drag;
    await saved("two keys to change places", (now) => now[6].label === "Go live" && now[0].label === "Screenshot");
    assert.deepEqual(cells(), { ...was, 0: was[6], 6: was[0] }, "with their ids and all that is known of them");
    // A dial by the display above it, and a key on a dial, which has no place for it.
    t.poke("drag 379 620 686 749");
    await saved("two dials to change places", (now) => now[8].id === "tracks" && now[10].id === "sound");
    t.poke("drag 530 333 686 749");
    await t.shows("refused", red);
    assert.deepEqual(cells(), { ...was, 0: was[6], 6: was[0], 8: was[10], 10: was[8] });

    // The menu, by the right button. Then a copy into the folder, and all of it undone.
    t.poke("press right wait 100");
    t.poke("move 371 492 press right");
    await t.shows("menu", red);
    t.poke(`${ESC} wait 100 key ctrl+46 click 689 333 ${ENTER} key ctrl+47`);
    await saved("the copy", (now) => now[2].kind.slices[4]?.label === "Play");
    assert.notEqual(cells()[2].kind.slices[4].id, "Play", "it is another one");
    await t.shows("copied", red);
    t.poke("key ctrl+44 key ctrl+44 key ctrl+44");
    await saved("all to be undone", (now) => now[0].label === "Go live");
    assert.deepEqual(cells(), was);
    assert.deepEqual(all().filter((_, n) => n !== 2), before.filter((_, n) => n !== 2), "the others were not touched");
    const { slices, tags, ...rest } = all()[2];
    assert.deepEqual([slices.length, tags, rest], [64, [], (({ slices, tags, ...rest }) => rest)(before[2])]);

    // Cut and put back it is another tile, with the settings its plugin keeps for it.
    t.poke("click 379 749 key ctrl+45 key ctrl+47");
    await saved("the dial to be back", (now) => now[8] && now[8].id !== "sound");
    const { id } = cells()[8].kind.slices[0];
    assert.notEqual(id, "Volume");
    await t.until("its settings", () => t.json(KEPT).instances[id]?.channel === 7);
    await t.until("the plugin to know them", () => t.dial.all().some((heard) => heard.what === "willAppear" && heard.context === id && heard.settings?.channel === 7));
    // A copy, and at once a copy of that.
    t.poke("click 533 749 key 111 click 686 749 key 111 click 379 749 key ctrl+32 key ctrl+32");
    await saved("two copies", (now) => now[9]?.kind.layout === "single" && now[10]?.kind.layout === "single");
    const copies = [9, 10].map((n) => cells()[n].kind.slices[0].id);
    await t.until("the settings of both", () => copies.every((copy) => t.json(KEPT).instances[copy]?.channel === 7));
  },
};

export const canvas = { canvas_dark: looks("dark"), canvas_light: looks("light"), canvas_edit };
