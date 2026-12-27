// The scenarios of run.mjs with the settings of a profile itself, in the window GPUI draws.
import assert from "node:assert/strict";
import { filled, profiles } from "./canvas.mjs";

const ENTER = "key 28", TAB = "key 15", ESC = "key 1", DOWN = "key 108", UNDO = "key ctrl+44", ABC = "key 30 key 48 key 46";
const RAD = "key 19 key 30 key 32", AWAY = "move 120 700";
const ABOUT = "940 178", NAME = "1120 257", LAYOUT = "1120 332", TAGS = "1120 445";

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
