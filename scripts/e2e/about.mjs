// The scenarios of run.mjs with the settings of a profile itself, in the window GPUI draws.
import assert from "node:assert/strict";
import { filled, profiles } from "./canvas.mjs";

const ENTER = "key 28", TAB = "key 15", ESC = "key 1", DOWN = "key 108", UNDO = "key ctrl+44", ABC = "key 30 key 48 key 46";
const STATE = "key 31 key 20 key 30 key 20 key 18", RAD = "key 19 key 30 key 32", AWAY = "move 120 700";
const ABOUT = "940 178", NAME = "1120 257", LAYOUT = "1120 332", TAGS = "1120 445";
const KEYS = "1105 563", NO_KEYS = "1241 563", HOLD = "1154 637";

/// The profiles of the canvas, one of them with a tag, where assistants can connect.
function setup(appearance) {
  return ({ write, settings, ...rest }) => {
    settings({ appearance, controlApi: { enabled: true } });
    const tagged = (list) => list.map((p) => ({ ...p, tags: p.id === "ring" ? ["Abc"] : [] }));
    profiles({ write: (name, what) => write(name, name === "deck_profiles.json" ? tagged(what) : what), ...rest });
  };
}

const red = (colours) => colours["238,17,17"] > 100, any = () => true;

export const about = {
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup: setup("dark"),
  async steps(t) {
    const all = () => t.json("deck_profiles.json");
    const saved = (what, test) => t.until(what, () => { try { return test(all()[0]); } catch { return false; } });
    t.open();
    t.poke(AWAY);
    await t.shows("first", red);
    const before = all()[0];
    t.poke(`click ${ABOUT} ${AWAY} wait 300`);
    await t.shows("about", red);
    assert.deepEqual(all()[0], before, "to look at them saves nothing");

    t.poke(`click ${NAME} key ctrl+30 ${ABC}`);
    await saved("the name", (p) => p.name === "abc");
    t.poke("click 1002 257 wait 600");
    await t.shows("icon", any);
    t.poke(`${ESC} wait 400`);

    // A tag that is typed, and one that another profile has.
    t.poke(`click ${TAGS} key 48 ${ENTER}`);
    await saved("the tag", (p) => p.tags.join() === "b");
    t.poke(`${"key 30"} wait 300`);
    await t.shows("offered", any);
    t.poke(`${DOWN} ${ENTER}`);
    await saved("the other's tag", (p) => p.tags.join() === "b,Abc");
    await t.shows("tags", red);

    // Another layout and back. What is in the profile stays.
    t.poke(`click ${LAYOUT} wait 400 ${RAD} wait 300`);
    await t.shows("layouts", any);
    t.poke(`${DOWN} ${ENTER} ${AWAY}`);
    await saved("the other layout", (p) => p.type === "radial");
    await t.shows("radial", any);
    assert.deepEqual(filled(all()[0].slices), filled(before.slices));
    t.poke(`${ESC} ${UNDO}`);
    await saved("the layout from before", (p) => p.type === "grid" && p.tags.length === 2);
    await t.shows("again", red);
    t.poke("click 1004 378");
    await saved("no titles", (p) => p.show_labels === false);
    await t.shows("untitled", red);
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};

export const about_light = {
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup: setup("light"),
  async steps(t) {
    t.open();
    t.poke(AWAY);
    await t.shows("first", red);
    // From the list, of the profile under the mouse.
    t.poke("move 120 347 wait 300 press right wait 300");
    await t.shows("menu", any);
    t.poke(`${DOWN} ${ENTER} ${AWAY}`);
    await t.shows("about", red);
    t.poke("click 1120 846 wait 500");
    await t.shows("question", any);
    t.poke(`${TAB} ${ENTER}`);
    await t.until("the profile to be gone", () => t.json("deck_profiles.json").map((p) => p.id).join() === "grid,plus,mixer");
    await t.shows("next", red);
  },
};

/// The shortcut of a profile. Nothing can be recorded here: there is no keyboard the engine could read.
const shortcut = (appearance) => ({
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup({ write, settings, ...rest }) {
    settings({ appearance, controlApi: { enabled: false } });
    // The menu's own, in another order.
    const keybind = { device: "hid", inputs: ["k:18", "k:17", "k:32"], label: "Alt + Ctrl + Space", mode: "toggle" };
    const late = { id: "late", name: "Late", icon: "moon", type: "radial", show_labels: true, slices: [], keybind };
    profiles({ write: (name, what) => write(name, name === "deck_profiles.json" ? [...what, late] : what), ...rest });
  },
  async steps(t) {
    const saved = (what, test) => t.until(what, () => { try { return test(t.json("deck_profiles.json")[4].keybind); } catch { return false; } });
    t.open();
    t.poke(AWAY);
    await t.shows("first", red);
    t.poke(`click 120 380 ${AWAY} click ${ABOUT} ${AWAY} wait 500`);
    await t.shows("taken", any);
    t.poke(`click ${HOLD} ${AWAY} wait 300`);
    await saved("how it opens", (keybind) => keybind.mode === "hold" && keybind.inputs.length === 3);
    t.poke(`click ${KEYS} ${AWAY} wait 500`);
    await t.shows("refused", any);
    t.poke(`click ${NO_KEYS} ${AWAY} wait 300`);
    await saved("no shortcut", (keybind) => !keybind);
    await t.shows("none", any);
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
});

export const about_shortcut = shortcut("dark");
export const about_shortcut_light = shortcut("light");

export const about_rules = {
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup({ write, settings, ...rest }) {
    settings({ appearance: "dark", controlApi: { enabled: false } });
    // The menu shows the first of its profiles, if no rule says otherwise.
    const late = { id: "late", name: "Late", icon: "moon", type: "radial", show_labels: true, slices: [] };
    profiles({ write: (name, what) => write(name, name === "deck_profiles.json" ? [...what, late] : what), ...rest });
  },
  async steps(t) {
    const rule = () => t.json("deck_profiles.json")[4].auto_open;
    const saved = (what, test) => t.until(what, () => { try { return test(rule()); } catch { return false; } });
    const under = await t.under();
    t.open();
    t.poke(AWAY);
    await t.shows("first", red);
    t.poke(`click 120 380 ${AWAY} click ${ABOUT} ${AWAY} wait 300`);
    await t.shows("none", any);
    const opened = async () => {
      t.overlay();
      const { view } = await t.menu.next("deck_view_open").then(() => t.menu.all().findLast((e) => e.what === "deck_view_open"));
      t.overlay("--overlay-close");
      await t.menu.next("deck_view_close");
      return view.profile;
    };
    t.mode("stay");
    assert.equal(await opened(), "ring");

    // The app under this window is one of those that are open.
    t.poke("click 1050 750");
    await saved("a condition", (rule) => rule.conditions[0].value === "");
    t.poke(`${AWAY} wait 300`);
    await t.shows("one", any);
    t.poke("click 1232 752 wait 400");
    await t.shows("open_apps", any);
    t.poke(`${DOWN} ${ENTER}`);
    await saved("the app", (rule) => rule.conditions[0].value);
    assert.equal(await opened(), "late", `not over ${rule().conditions[0].value}`);

    // Its window is as large as the screen.
    t.poke(`click 1050 795 wait 300 ${AWAY}`);
    await saved("another condition", (rule) => rule.conditions[1]?.kind === "title");
    await t.shows("two", any);
    t.poke(`click 1105 715 wait 400 ${STATE} wait 300`);
    await t.shows("kinds", any);
    // The first one found is picked already ("is", the one below it is "isn't").
    t.poke(ENTER);
    await saved("the window's state", ({ conditions }) => conditions[1].signal === "core.window.state" && !conditions[1].not && conditions[1].value.length === 0);
    t.poke(`wait 300 click 1120 751 wait 400 ${DOWN} ${ENTER} wait 200`);
    await saved("the first state", ({ conditions }) => conditions[1].value.join() === "normal");
    assert.equal(await opened(), "ring", "it isn't a normal window");
    t.poke(`${DOWN} ${ENTER} wait 200`);
    await saved("two of them", ({ conditions }) => conditions[1].value.join() === "normal,maximized");
    await t.shows("states", any);
    t.poke(`${ESC} wait 300`);
    assert.equal(await opened(), "late");

    // Where the mouse is, with an area of one's own.
    t.poke(`click 1105 715 wait 400 key 25 key 24 key 23 key 49 key 20 wait 300 ${ENTER}`);
    await saved("an area", ({ conditions }) => conditions[1].kind === "screen" && !conditions[1].not && conditions[1].x1 === 0.5);
    t.poke(`wait 300 click 1120 751 wait 400 key 30 key 49 key 24 key 20 key 35 wait 300 ${DOWN} ${ENTER}`);
    await saved("another area", ({ conditions }) => conditions[1].x0 === 0.1);
    // Without the first condition there's room for all of it.
    t.poke(`click 1241 631 wait 300 ${AWAY}`);
    await saved("one of them", ({ conditions }) => conditions.length === 1 && conditions[0].x0 === 0.1);
    await t.shows("area", any);
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};
