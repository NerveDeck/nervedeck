// The scenario of run.mjs with the dialog an icon is picked in, in the window GPUI draws.
import assert from "node:assert/strict";
import { LAYOUTS } from "./canvas.mjs";

/// A square of one colour, as the user would bring it.
const square = (colour) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="${colour}"/></svg>`;
/// A small red disc that is a large yellow one half of the time.
const PULSE = Buffer.from("R0lGODlhGAAYAIEAAAAAANw8HgAAAAAAACH/C05FVFNDQVBFMi4wAwEAAAAh+QQJHgAAACwAAAAAGAAYAAAIQQABCBxIsKDBgwgTKlzIsKHDhxAjSjwYoGJFiRYzQszI0SHHjw0/dmQoUiPJkhdPovRYciPIiCMnypxJs6ZNmgEBACH5BAkeAAEALAAAAAAYABgAgfq+KAAAAAAAAAAAAAhWAAMIHEiwoMGDCBMqFAigoUMACwk+nNgwIsWLCi9qRKixo8GOIAuC9DhwZEiGJjeiTEmxJMuWK186dClzZsyaEmtCzIlTpEyOLDOatHgyYgCMRpMSDAgAOw==", "base64");
const key = (id, icon, more = {}) => ({ id, label: id, icon, kind: { type: "key", plugin: "nervedeck-actions", action_type: "lock", inputs: {}, ...more } });

const GO = "371 333", RED = "530 333", ICON = "1002 257";
/// In the dialog: the first of the recent icons, the user's own two, and the button for none.
const RECENT = "412 347", MOVING = "412 435", OWN = "464 435", NONE = "876 752";
const ENTER = "key 28", DOWN = "key 108", RIGHT = "key 106", ESC = "key 1", UNDO = "key ctrl+44", MIC = "key 50 key 23 key 46";

export const picker = {
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup({ write, settings, plugin }) {
    settings({ appearance: "dark" });
    plugin("com.example.deck", "Fake Deck", { Devices: { Layouts: LAYOUTS } });
    write("icons/imports/red.svg", square("#e11"));
    write("icons/imports/discord/pulse.gif", PULSE);
    write("icons/packs/lava/pack.json", { name: "Lava Light", author: "Ada", icons: [...Array(24).keys()].map((n) => ({ path: `lava-${n}.svg`, name: `Lava ${n}`, tags: ["glow"], animated: false })) });
    for (let n = 0; n < 24; n++) write(`icons/packs/lava/icons/lava-${n}.svg`, square(`hsl(${n * 15}, 80%, 50%)`));
    write("recent-icons.json", ["mic", "packs/lava/icons/lava-3.svg", "imports/gone.png", "house"]);
    write("deck_profiles.json", [{ id: "plus", name: "Streaming", icon: "radio", type: "oa-com-example-deck:plus", show_labels: true, slices: [key("Go", "rocket"), key("Red", "imports/red.svg")] }]);
  },
  async steps(t) {
    const any = () => true;
    const icon = (cell) => t.json("deck_profiles.json").find((profile) => profile.id === "plus").slices[cell].icon;
    const saved = (what, test) => t.until(what, () => { try { return test(); } catch { return false; } });
    await t.menu.next("attach");
    t.open();
    t.poke("move 120 700");
    await t.shows("first", (colours) => Object.keys(colours).length > 50);
    t.poke(`click 120 347 wait 300 click ${GO} move 120 700 wait 300`);
    await t.shows("button", any);

    // Everything there is. An animation plays while the mouse is on it, and is at rest otherwise.
    const yellow = (colours) => colours["250,190,40"] > 200;
    t.poke(`click ${ICON} move 120 700 wait 600`);
    await t.shows("all", (colours) => colours["238,17,17"] > 1000 && !yellow(colours));
    await t.sleep(400);
    await t.shows("rest", (colours) => !yellow(colours));
    t.poke(`move ${MOVING}`);
    await t.shows("plays", yellow);

    // Searched, and picked without the mouse.
    t.poke(`${MIC} wait 200`);
    await t.shows("searched", any);
    t.poke(`${DOWN} ${RIGHT} wait 200`);
    await t.shows("keyboard", any);
    t.poke(ENTER);
    await saved("the icon that was searched", () => icon(0) === "mic-2");
    await t.shows("picked", any);
    assert.deepEqual(t.json("recent-icons.json"), ["mic-2", "mic", "packs/lava/icons/lava-3.svg", "house"]);

    // One of the user's own, and none.
    t.poke(`click ${GO} click ${ICON} wait 500 click ${OWN}`);
    await saved("the user's own icon", () => icon(0) === "imports/red.svg");
    // The dialog is over the key until it has faded out.
    t.poke(`wait 400 click ${RED} click ${ICON} wait 500 click ${NONE}`);
    await saved("no icon", () => icon(1) === null);
    await t.shows("none", any);
    // Closed, and nothing is picked.
    t.poke(`wait 400 click ${RED} click ${ICON} wait 500 ${ESC} wait 400 click ${GO} ${UNDO} ${UNDO} ${UNDO}`);
    await saved("all to be undone", () => icon(0) === "rocket" && icon(1) === "imports/red.svg");
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};
