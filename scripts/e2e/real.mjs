// The scenarios of run.mjs with the real menu: what is seen on the screen and what reaches the app under it.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";

const key = (id, label, icon, command) => ({ id, label, icon, kind: { type: "key", plugin: "nervedeck-actions", action_type: "run", inputs: { command } } });
const writes = (dir, id, word, icon = "play") => key(id, word, icon, `sh -c 'echo ${word} >> ${dir}/ran'`);
const ran = (t) => (existsSync(`${t.E2E}/ran`) ? readFileSync(`${t.E2E}/ran`, "utf8").trim().split("\n") : []);
const attached = (t) => t.until("the menu", () => existsSync(`${t.home}/plugin-devices.json`) && t.json("plugin-devices.json").length === 1, 15000);

/// Slot `i` of a ring around (x, y), in poke's words.
const slot = (i, x, y, distance = 112) => `${Math.round(x + distance * Math.sin((i * Math.PI) / 4))} ${Math.round(y - distance * Math.cos((i * Math.PI) / 4))}`;
const FOLDER = 2, LINK = 3, DIAL = 4;
/// What the editor puts first in every folder.
export const BACK = { id: "f-back", label: "Back", icon: "arrow-left", show_title: true, kind: { type: "back" } };

/// As a profile names a plugin's action (`full_id` in nervedeck-core's sd_manifest.rs).
export const actionId = (plugin, action) => `${plugin}-${action}-${createHash("sha1").update(`${plugin}:${action}`).digest("hex").slice(0, 8)}`;

/// The plugin with one dial (fake-dial.cjs).
export const fakeDial = (plugin) =>
  plugin("com.example.dial", "Fake Dial", { Actions: [{ UUID: "com.example.dial.level", Name: "Level", Icon: "icon", Controllers: ["Encoder"], States: [{ Image: "icon" }], Encoder: { layout: "$B1" } }] }, "fake-dial.cjs");

/// Two rings: keys, a folder, a link to the other one and that dial.
const rings = ({ dir, write, plugin }) => {
  fakeDial(plugin);
  write("deck_profiles.json", [{
    id: "ring", name: "Ring", type: "radial", show_labels: true,
    slices: [
      writes(dir, "r0", "zero"), writes(dir, "r1", "one", "scissors"),
      { id: "f", label: "Files", icon: "folder", kind: { type: "folder", slices: [BACK, writes(dir, "in1", "inner", "file"), writes(dir, "in2", "second", "image")] } },
      { id: "l", label: "Other", icon: "arrow-right", kind: { type: "link", profile_id: "other" } },
      { id: "d", label: "Level", icon: "volume-2", kind: { type: "dial", plugin: "oa-com-example-dial", action_type: actionId("oa-com-example-dial", "level"), inputs: {}, min: 0, max: 100, unit: "%" } },
    ],
  }, { id: "other", name: "Other", type: "radial", show_labels: true, slices: [writes(dir, "o0", "other")] }]);
};

const shown = (t) => (t.radialLog().match(/on the screen/g) ?? []).length;
/// Opens the menu with the pointer at (x, y) and waits until it is on the screen.
async function open(t, x, y, ...how) {
  const before = shown(t);
  t.poke(`move ${x} ${y}`);
  t.overlay(...how);
  await t.until("the ring", () => shown(t) > before);
}
/// A page takes a moment to draw what is new in it, which nobody is told of.
const drawn = (t) => t.sleep(250);

/// The menu is gone by itself: the first click lands in the window below. (Not one more: it would close a menu
/// that was still there, and hide that.)
async function gone(t, under, x, y) {
  await t.sleep(400);
  const before = under.count("press");
  t.poke(`click ${x} ${y}`);
  await t.until("the click in the window below, with the menu gone", () => under.count("press") > before, 1000);
}

/// The first opening, held and let go of without a movement, chooses nothing. The ring is where a pointer that is
/// wrongly said to have moved would run a key: XWayland starts with it in the middle of the screen.
const still = (x, y) => ({
  real: true,
  setup: rings,
  async steps(t) {
    const under = await t.under();
    await attached(t);
    await open(t, x, y, "--overlay-down");
    await drawn(t);
    t.picture("still");
    t.overlay("--overlay-up");
    await gone(t, under, x, y);
    assert.deepEqual(ran(t), []);
  },
});

export const real = {
  /// The ring comes up at the pointer; a click on a slot runs it, in the app that was in front all along.
  radial: {
    real: true,
    setup: rings,
    async steps(t) {
      const under = await t.under();
      await attached(t);
      await open(t, 500, 400);
      t.picture("open");
      t.poke(`move ${slot(1, 500, 400)}`);
      await drawn(t);
      t.picture("aimed");
      t.poke("press left");
      await t.until("the chosen key", () => ran(t).at(-1) === "one");
      t.poke("key 30");
      await t.until("a key in the app", () => under.all().some((e) => e.what === "key" && e.name === "a"));
      assert.equal(under.count("press"), 0, "the click was the menu's");
      assert.ok(!under.all().some((e) => e.what === "focus" && !e.on), "the app kept the focus");
      // Further out than the slots still is their direction; a click a long way off closes, and stays the menu's.
      await open(t, 500, 400);
      t.poke(`click ${slot(0, 500, 400, 200)}`);
      await t.until("the key in that direction", () => ran(t).at(-1) === "zero");
      await open(t, 500, 400);
      t.poke("click 900 400");
      assert.equal(under.count("press"), 0, "nor does a click that closes reach it");
      await gone(t, under, 900, 400);
      // The right button closes, wherever it is; so does the middle.
      await open(t, 500, 400);
      t.poke(`move ${slot(1, 500, 400)} press right`);
      await gone(t, under, 500, 400);
      await open(t, 500, 400);
      const presses = under.count("press");
      t.poke("press left");
      await t.sleep(200);
      assert.equal(under.count("press"), presses, "the click in the middle was the menu's");
      await gone(t, under, 500, 400);
      assert.deepEqual(ran(t), ["one", "zero"], "nothing else ran");
    },
  },

  /// Folders open in place, a link goes to the other ring, and a dial turns without closing.
  radial_inside: {
    real: true,
    setup: rings,
    async steps(t) {
      const under = await t.under();
      await attached(t);
      await open(t, 600, 500);
      t.poke(`click ${slot(FOLDER, 600, 500)}`);
      await drawn(t);
      t.picture("folder");
      // The middle goes back out, and so does the slot at the top.
      t.poke("click 600 500");
      await drawn(t);
      t.poke(`click ${slot(FOLDER, 600, 500)}`);
      await drawn(t);
      t.poke(`click ${slot(0, 600, 500)}`);
      await drawn(t);
      assert.deepEqual(ran(t), []);
      t.poke(`click ${slot(FOLDER, 600, 500)}`);
      await drawn(t);
      t.poke(`click ${slot(1, 600, 500)}`);
      await t.until("the key in the folder", () => ran(t).at(-1) === "inner");

      await open(t, 600, 500);
      t.poke(`move ${slot(DIAL, 600, 500)}`);
      await drawn(t);
      t.poke("wheel 3");
      await t.until("the dial's new level", () => t.dial.all().at(-1)?.level === 65);
      await drawn(t);
      t.picture("dial");
      t.poke("wheel -1");
      await t.until("one back", () => t.dial.all().at(-1)?.level === 60);
      t.poke("press middle");
      await t.until("its press", () => t.dial.all().at(-1)?.what === "dialUp");
      assert.equal(t.dial.all().at(-1).level, 50);
      assert.equal(under.count("wheel") + under.count("press"), 0, "the wheel was the menu's");

      t.poke(`click ${slot(LINK, 600, 500)}`);
      await drawn(t);
      t.picture("other");
      t.poke(`click ${slot(0, 600, 500)}`);
      await t.until("the other ring's key", () => ran(t).at(-1) === "other");
      await gone(t, under, 600, 500);
      assert.deepEqual(ran(t), ["inner", "other"]);
    },
  },

  /// Hold the shortcut, point, let go.
  radial_hold: {
    real: true,
    setup: rings,
    async steps(t) {
      const under = await t.under();
      await attached(t);
      await open(t, 500, 400, "--overlay-down");
      t.poke(`move ${slot(1, 500, 400)}`);
      await drawn(t);
      assert.deepEqual(ran(t), [], "nothing runs while it is held");
      t.overlay("--overlay-up");
      await t.until("the chosen key", () => ran(t).at(-1) === "one");
      // Over nothing it just closes.
      await open(t, 500, 400, "--overlay-down");
      t.overlay("--overlay-up");
      await gone(t, under, 500, 400);
      // On a folder it stays open, in the folder, and a click chooses.
      await open(t, 500, 400, "--overlay-down");
      t.poke(`move ${slot(FOLDER, 500, 400)}`);
      t.overlay("--overlay-up");
      await drawn(t);
      t.poke(`click ${slot(1, 500, 400)}`);
      await t.until("the key in the folder", () => ran(t).at(-1) === "inner");
      // Quicker than the ring: down, flick and up at once.
      t.poke("move 500 400");
      t.overlay("--overlay-down");
      t.overlay("--overlay-up");
      await t.sleep(600);
      await gone(t, under, 500, 400);
      assert.deepEqual(ran(t), ["one", "inner"]);
    },
  },

  /// In the open, and in a corner, where the ring is beside the pointer.
  radial_still: still(500, 650),
  radial_still_corner: still(5, 995),

  /// Two screens: it opens on the one with the pointer, and all of it stays on that screen in a corner.
  radial_screens: {
    real: true, screens: 2,
    setup: rings,
    async steps(t) {
      await t.under();
      await attached(t);
      await open(t, 1900, 500);
      t.picture("second");
      t.poke(`click ${slot(1, 1900, 500)}`);
      await t.until("a key on the second screen", () => ran(t).at(-1) === "one");
      await open(t, 1305, 995);
      t.picture("corner");
      const room = 112 + 26 + 26;
      t.poke(`click ${slot(0, 1300 + room, 1000 - room)}`);
      await t.until("a key in the corner", () => ran(t).at(-1) === "zero");
      await open(t, 300, 300);
      t.poke(`click ${slot(1, 300, 300)}`);
      await t.until("a key on the first screen", () => ran(t).at(-1) === "one");
    },
  },

  /// Over a full-screen app, which may have captured the mouse, the menu takes the focus and gives it back.
  /// To the rules that app stays the one in front: a deck next to it keeps its profile.
  radial_fullscreen: {
    real: true,
    // Which app was in front, for the day the deck does notice.
    env: { RUST_LOG: "info,nervedeck_events=debug,zbus=warn,tracing=warn" },
    setup(s) {
      rings(s);
      s.plugin("com.example.deck", "Fake Deck", { Devices: { Layouts: [{ id: "keys3x2", label: "Mini", matrix: [["key", "key", "key"], ["key", "key", "key"]] }] } });
      const type = "oa-com-example-deck:keys3x2";
      s.write("plugin-devices.json", [{ id: "oa-com-example-deck:deck", plugin: "oa-com-example-deck", device_id: "deck", profile_type: type, label: "Fake Deck", enabled: true, deck_default: "plain" }]);
      const list = JSON.parse(readFileSync(`${s.home}/deck_profiles.json`, "utf8"));
      s.write("deck_profiles.json", [...list,
        { id: "plain", name: "Plain", type, slices: [writes(s.dir, "p0", "plain")] },
        { id: "game", name: "Game", type, slices: [writes(s.dir, "g0", "game")], auto_open: { conditions: [{ kind: "title", value: "Under" }] } }]);
    },
    async steps(t) {
      await t.until("both devices", () => t.json("plugin-devices.json").length === 2, 15000);
      const under = await t.under("--fullscreen");
      const profiles = () => t.deck.all().filter((e) => e.what === "deck-view" || e.what === "deck_view_open").map((e) => (e.view ?? e.payload.view ?? e.payload).profile);
      await t.until("the deck's profile for the app", () => profiles().at(-1) === "game");
      const before = profiles().length;
      const ranBefore = ran(t).length;
      await open(t, 500, 400);
      assert.equal(under.all().filter((e) => e.what === "focus").at(-1).on, false, "the app let go of the focus");
      t.picture("fullscreen");
      await t.sleep(400);
      t.poke(`click ${slot(1, 500, 400)}`);
      await t.until("the chosen key", () => ran(t).length > ranBefore && ran(t).at(-1) === "one");
      await t.until("the app's focus", () => under.all().filter((e) => e.what === "focus").at(-1).on);
      t.poke("key 30");
      await t.until("a key in the app", () => under.all().some((e) => e.what === "key" && e.name === "a"));
      await t.sleep(300);
      assert.deepEqual(profiles().slice(before), [], "the deck never noticed");
    },
  },

  /// The plugin dies with the menu open: the screen is free, and it is there again for the next time.
  radial_killed: {
    real: true,
    setup: rings,
    async steps(t) {
      const under = await t.under();
      await attached(t);
      await open(t, 500, 400);
      t.kill("radial-linux");
      await gone(t, under, 500, 400);
      t.poke("key 30");
      await t.until("a key in the app", () => under.all().some((e) => e.what === "key" && e.name === "a"));
      await t.until("the menu again", async () => {
        t.overlay();
        await t.sleep(700);
        return shown(t) > 1;
      }, 15000);
      t.poke(`click ${slot(1, 500, 400)}`);
      await t.until("the chosen key", () => ran(t).at(-1) === "one");
    },
  },
};
