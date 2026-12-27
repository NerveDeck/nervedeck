// The scenario of run.mjs with the actions a free place is offered, in the window GPUI draws.
import assert from "node:assert/strict";
import { filled, LAYOUTS } from "./canvas.mjs";
import { actionId, BACK, fakeDial } from "./real.mjs";

const lock = (id) => ({ id, label: id, icon: "lock", kind: { type: "key", plugin: "nervedeck-actions", action_type: "lock", inputs: {} } });
const EMPTY = { id: "", kind: { type: "empty" } };
const SCENES = "530 333", FREE = "689 333", FIFTH = "371 492", SIXTH = "530 492", LAST = "848 492", DIAL = "379 749", SECOND_DIAL = "533 749";
/// Rows of the list: what holds others, the first action and a plugin's.
const ROWS = { first: "1080 291", second: "1080 323", third: "1080 355", action: "1080 419", plugins: "1080 483" };
const ENTER = "key 28", DOWN = "key 108", MUTE = "key 50 key 22 key 20 key 18", LEVEL = "key 38 key 18 key 47";
/// The window is there.
const drawn = (colours) => Object.keys(colours).length > 50;

export const add = {
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup({ write, settings, plugin }) {
    settings({ appearance: "light" });
    fakeDial(plugin);
    plugin("com.example.deck", "Fake Deck", { Devices: { Layouts: LAYOUTS } });
    const profile = (id, name, type, slices) => ({ id, name, icon: "radio", type, show_labels: true, slices });
    const scenes = { id: "Scenes", label: "Scenes", icon: "layout-grid", kind: { type: "folder", slices: [{ ...BACK, id: "scenes-back" }] } };
    write("deck_profiles.json", [profile("plus", "Streaming", "oa-com-example-deck:plus", [lock("Go"), scenes, EMPTY]), profile("ring", "Quick actions", "radial", [lock("Go")]), profile("other", "Studio", "oa-com-example-deck:plus", [])]);
  },
  async steps(t) {
    await t.menu.next("attach");
    t.open();
    t.poke("move 120 700");
    await t.shows("first", drawn);
    const all = () => filled(t.json("deck_profiles.json")[0].slices);
    const saved = (what, test) => t.until(what, () => { try { return test(all()); } catch { return false; } });
    const before = all();
    // A ring has places for both.
    t.poke("click 773 376 click 1222 182 move 120 700 wait 200");
    await t.shows("ring", drawn);

    // Clicked. Its settings are next.
    t.poke(`click 120 347 wait 300 click ${FREE} move 120 700 wait 200`);
    await t.shows("keys", drawn);
    t.poke(`click ${ROWS.action}`);
    await saved("the action", (now) => now[2].kind.action_type === "launch" && now[2].label === "Launch App");
    await t.shows("added", drawn);

    // Dragged: back onto its own row, onto what has something already, and to where it should be.
    const [x, y] = ROWS.second.split(" ");
    t.poke(`click ${FIFTH} wait 200 drag ${x} ${y} ${+x + 60} ${y} wait 200 drag ${x} ${y} ${SCENES}`);
    const drag = t.poking(`move ${x} ${y} down left move 1000 400 move ${LAST} wait 2500 up left`);
    await t.sleep(600);
    await t.shows("dragged", drawn);
    await drag;
    await saved("the folder", (now) => now[7].kind.type === "folder");
    assert.deepEqual(Object.keys(all()), ["0", "1", "2", "7"]);
    assert.equal(all()[1].label, "Scenes");

    // Searched, without the mouse.
    t.poke(`click ${FIFTH} ${ENTER} ${MUTE} wait 200`);
    await t.shows("search", drawn);
    t.poke(ENTER);
    await saved("the action that was searched", (now) => now[4].kind.action_type.includes("mute"));

    // A link leads nowhere until a profile is chosen.
    t.poke(`click ${SIXTH} click ${ROWS.third} wait 200`);
    await saved("the link", (now) => now[5].kind.type === "link" && now[5].kind.profile_id === null);
    await t.shows("link", drawn);
    t.poke(`click ${SIXTH} click 1120 333 wait 300 ${DOWN} ${ENTER}`);
    await saved("where it leads", (now) => now[5].kind.profile_id === "other");

    // The action of a plugin, alone on a dial and as one of several.
    const level = actionId("oa-com-example-dial", "level");
    t.poke(`click ${DIAL} move 120 700 wait 200`);
    await t.shows("dials", drawn);
    t.poke(`click ${ROWS.plugins}`);
    await saved("the dial", (now) => now[8].kind.layout === "single" && now[8].kind.slices[0].kind.action_type === level);
    t.poke(`click ${SECOND_DIAL} click ${ROWS.first} wait 200`);
    await saved("the stack", (now) => now[9].kind.layout === "stack");
    await t.shows("stack", drawn);
    t.poke(`click ${SECOND_DIAL} ${ENTER} wait 200 ${ENTER} ${LEVEL} ${ENTER}`);
    await saved("a dial in the stack", (now) => now[9].kind.slices[0].kind.action_type === level);
    await t.shows("stacked", drawn);

    t.poke("key ctrl+44 ".repeat(8).trim());
    await saved("all to be undone", (now) => !now[2]);
    assert.deepEqual(all(), before);
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};
