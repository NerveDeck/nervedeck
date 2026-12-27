// The scenario of run.mjs with the list of profiles in the window GPUI draws.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { profiles } from "./canvas.mjs";

const ENTER = "key 28", ESC = "key 1", UP = "key 103", TAB = "key 15", ABC = "key 30 key 48 key 46";

/// What the fake dial's plugin keeps for each of its tiles.
const SETTINGS = "plugin-data/oa-com-example-dial/plugin-settings.json";

export const list = {
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup({ write, settings, ...rest }) {
    settings({ appearance: "dark" });
    profiles({ write, ...rest });
    write(SETTINGS, { instances: { Volume: { step: 7 } } });
  },
  async steps(t) {
    const red = (colours) => colours["238,17,17"] > 100, any = () => true;
    const all = () => t.json("deck_profiles.json");
    const names = () => { try { return all().map((p) => p.name).join(", "); } catch { return ""; } };
    const saved = (what) => t.until(`${what}, not ${names()}`, () => names() === what);
    await t.menu.next("attach");
    const files = await t.files();
    t.open();
    t.poke("move 120 700");
    await t.shows("first", red);
    const first = all()[0];

    // A new one, which is named as it is made, and a copy of it.
    t.poke("click 120 260 key ctrl+49");
    await saved("Everyday, Quick actions, Streaming, Mixer, New profile");
    await t.shows("naming", any);
    t.poke(`${ABC} ${ENTER}`);
    await saved("Everyday, Quick actions, Streaming, Mixer, abc");
    assert.deepEqual([all()[4].type, all()[4].slices.length], ["grid", 64]);
    t.poke("key ctrl+32");
    await saved("Everyday, Quick actions, Streaming, Mixer, abc, abc copy");
    await t.shows("copied", any);
    // Up past the other ones with its layout, wherever they are.
    t.poke(`${ESC} wait 100 key ctrl+103`);
    await saved("Everyday, Quick actions, Streaming, Mixer, abc copy, abc");
    t.poke("key ctrl+103");
    await saved("abc copy, Everyday, Quick actions, Streaming, Mixer, abc");

    // The menu and the question before one is deleted.
    t.poke("click 120 296 wait 600 press right");
    await t.shows("list_menu", red);
    t.poke(`${UP} ${ENTER}`);
    await t.shows("question", any);
    t.poke(`${ESC} wait 400 key 111 wait 400 ${ESC} wait 400`);
    await saved("abc copy, Everyday, Quick actions, Streaming, Mixer, abc");
    // Enter alone is Cancel.
    t.poke(`click 120 260 wait 600 key 111 wait 500 ${ENTER} wait 400 key 111 wait 500 ${TAB} ${ENTER}`);
    await saved("Everyday, Quick actions, Streaming, Mixer, abc");
    assert.deepEqual({ ...all()[0], tags: undefined }, { ...first, tags: undefined }, "the others were not touched");

    // One is shared and comes back. The dialog that is closed says nothing.
    const share = `click 120 260 wait 600 press right wait 300 ${UP} ${UP} ${ENTER}`;
    t.poke(share);
    assert.equal((await files.next("SaveFile")).name, "Everyday.json");
    await t.shows("closed", red);
    const file = `${t.E2E}/shared.json`;
    files.pick(file);
    t.poke(share);
    await t.until("the file", () => existsSync(file));
    assert.deepEqual(JSON.parse(readFileSync(file, "utf8")).profiles.map((p) => p.name), ["Everyday"]);
    await t.shows("shared", red);
    t.poke("click 232 182 wait 400");
    await t.shows("add", red);
    t.poke(`${UP} ${UP} ${ENTER}`);
    await files.next("OpenFile");
    await saved("Everyday, Quick actions, Streaming, Mixer, abc, Everyday (imported)");
    await t.shows("imported", red);

    // A copy has what a plugin keeps for a tile: that isn't in the profile, but goes by the tile's id.
    t.poke("click 120 419 wait 300 key ctrl+32");
    await saved("Everyday, Quick actions, Quick actions copy, Streaming, Mixer, abc, Everyday (imported)");
    const dial = all()[2].slices[6];
    assert.ok(dial.label === "Volume" && dial.id !== "Volume");
    await t.until("the copied dial's settings", () => t.json(SETTINGS).instances[dial.id]?.step === 7);
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};
