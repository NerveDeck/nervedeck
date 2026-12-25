// The scenarios of run.mjs with the real menu: what is seen on the screen and what reaches the app under it.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";

const key = (id, label, icon, command) => ({ id, label, icon, kind: { type: "key", plugin: "nervedeck-actions", action_type: "run", inputs: { command } } });
const writes = (dir, id, word, icon = "play") => key(id, word, icon, `sh -c 'echo ${word} >> ${dir}/ran'`);
const ran = (t) => (existsSync(`${t.E2E}/ran`) ? readFileSync(`${t.E2E}/ran`, "utf8").trim().split("\n") : []);
const attached = (t) => t.until("the menu", () => existsSync(`${t.home}/plugin-devices.json`) && t.json("plugin-devices.json").length === 1, 15000);
/// Slot `i` of a ring around (x, y), in poke's words.
const slot = (i, x, y, distance = 112) => `${Math.round(x + distance * Math.sin((i * Math.PI) / 4))} ${Math.round(y - distance * Math.cos((i * Math.PI) / 4))}`;

export const real = {
  /// The ring comes up at the pointer; a click on a slot runs it, in the app that was in front all along.
  radial: {
    real: true,
    setup({ dir, write }) {
      write("deck_profiles.json", [{
        id: "ring", name: "Ring", type: "radial", show_labels: true,
        slices: [
          writes(dir, "r0", "zero"), writes(dir, "r1", "one", "scissors"),
          { id: "f", label: "Files", icon: "folder", kind: { type: "folder" }, slices: [writes(dir, "in1", "inner", "file")] },
          { id: "l", label: "Other", icon: "arrow-right", kind: { type: "link", profile_id: "other" } },
          { id: "d", label: "Volume", icon: "volume-2", kind: { type: "dial", plugin: "nervedeck-actions", action_type: "system-volume", inputs: {} } },
        ],
      }, { id: "other", name: "Other", type: "radial", show_labels: true, slices: [writes(dir, "o0", "other")] }]);
    },
    async steps(t) {
      const under = await t.under();
      await attached(t);
      t.poke("move 500 400");
      t.overlay();
      await t.sleep(1000);
      t.picture("open");
      console.log(t.radialLog());
      t.poke(`click ${slot(1, 500, 400)}`);
      await t.until("the chosen key", () => ran(t).at(-1) === "one");
      t.poke("key 30");
      await t.until("a key in the app", () => under.all().some((e) => e.what === "key" && e.name === "a"));
      assert.ok(!under.all().some((e) => e.what === "press"), "the click was the menu's");
    },
  },
};
