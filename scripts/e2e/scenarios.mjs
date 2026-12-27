// The scenarios of run.mjs: what is in the app's folder before it starts (`setup`, outside the sandbox)
// and what happens (`steps`, inside it, with the tools of inside.mjs).
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { about, about_light, about_rules, about_shortcut, about_shortcut_light } from "./about.mjs";
import { add } from "./add.mjs";
import { canvas } from "./canvas.mjs";
import { devices, devices_light, devices_pair } from "./devices.mjs";
import { plugins, plugins_light } from "./plugins.mjs";
import { picker, picker_add, picker_packs } from "./picker.mjs";
import { inspector } from "./inspector.mjs";
import { list } from "./list.mjs";
import { real } from "./real.mjs";
import { settings } from "./settings.mjs";

const key = (id, label, action_type, inputs = {}) => ({ id, label, icon: "play", kind: { type: "key", plugin: "nervedeck-actions", action_type, inputs } });
/// A key that writes `word` into the file `ran` of the scenario.
const writes = (dir, id, word) => key(id, word, "run", { command: `sh -c 'echo ${word} >> ${dir}/ran'` });
const dial = (id) => ({ id, label: "Volume", icon: "volume-2", kind: { type: "dial", plugin: "nervedeck-actions", action_type: "system-volume", inputs: {} } });
const ran = (t) => (existsSync(`${t.E2E}/ran`) ? readFileSync(`${t.E2E}/ran`, "utf8").trim().split("\n") : []);
const titles = (view) => view.tiles.map((x) => x.title ?? "");
const icons = (view) => view.tiles.map((x) => x.icon?.id).filter(Boolean);

/// A JPEG of one grey pixel, and the name a chosen picture is stored under.
const JPEG = Buffer.from("/9j/4AAQSkZJRgABAQEAYABgAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAEBAREA/8QAFAABAAAAAAAAAAAAAAAAAAAACf/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AKp//2Q==", "base64");
const JPEG_HASH = createHash("sha256").update(JPEG).digest("hex");

/// A phone that is paired already, with a picture of its own and one key to show.
function paired({ dir, write, phone }) {
  const [key, host] = [0, 1].map(() => JSON.parse(execFileSync(phone, ["key"], { encoding: "utf8" })));
  write("phone-key", key.private);
  write("link-key", host.private); // the app makes one when a phone first connects
  write("approved-clients.json", [{ id: "p1", token: "", public_key: key.public, label: "Fake phone", approved_at: "1", phone_id: "fake-phone-0001", background: JPEG_HASH }]);
  write(`phone_backgrounds/${JPEG_HASH}.jpg`, JPEG);
  write("deck_profiles.json", [{ id: "grid", name: "Grid", icon: "play", type: "grid", show_labels: true, slices: [writes(dir, "g0", "phone")] }]);
}

/// The menu still works: it opens and closes.
async function opens(t) {
  t.mode("stay");
  t.overlay();
  const open = await t.menu.next("deck_view_open");
  assert.equal(open.ok, true, `refused: ${open.error}`);
  t.overlay("--overlay-close");
  await t.menu.next("deck_view_close");
}

export const scenarios = {
  ...real,
  ...canvas,
  list,
  inspector,
  about, about_light, about_rules, about_shortcut, about_shortcut_light,
  add,
  devices, devices_light, devices_pair,
  plugins, plugins_light,
  picker, picker_add, picker_packs,
  settings,

  /// A new user installs the menu: there is a ring to start with, and choosing runs.
  first_menu: {
    async steps(t) {
      const attached = await t.menu.next("attach");
      assert.ok(attached.ok && attached.extensions.includes("devicesOnDemand"), JSON.stringify(attached));
      t.overlay();
      const { params } = await t.menu.next("deck_view_open");
      const { view } = t.menu.all().find((e) => e.what === "deck_view_open");
      assert.equal(params.session, 1);
      assert.equal(view.layout, "radial");
      assert.equal(view.tiles.length, 8);
      assert.ok(icons(view).length >= 7, "the sample ring has icons");
      // The shortcut's second press closes, and so does the plugin's own close.
      t.overlay();
      assert.equal((await t.menu.next("dismiss")).payload.session, 1);
      await t.menu.next("deck_view_close");
      const [device] = t.json("plugin-devices.json");
      assert.ok(device.enabled, "installing it was the choice");
      assert.deepEqual(device.keybind.inputs, ["k:17", "k:18", "k:32"]);
    },
  },

  /// Starting the app a second time opens the window of the one that runs, and its page gets its data. The
  /// window is a process of its own: the app outlives its crash and opens another.
  window: {
    env: { NERVEDECK_WINDOW: "web" },
    async steps(t) {
      await t.menu.next("attach");
      // A debug build takes its page from here (`devUrl`).
      spawn("python3", ["-m", "http.server", "3000", "-d", join(import.meta.dirname, "../../app/dist")], { stdio: "ignore" });
      const drawn = () => t.shows("window", (colours) => Object.keys(colours).length > 1000);
      assert.deepEqual(t.windows(), [], "started hidden");
      t.open();
      await drawn();
      const [first, ...more] = t.windows();
      assert.deepEqual(more, []);
      t.open();
      await t.sleep(500);
      assert.deepEqual(t.windows(), [first], "the one that is open comes to the front");

      process.kill(first, "SIGKILL");
      await t.until("the app to notice", () => t.log().includes("The window ended by itself"));
      t.picture("closed");
      await opens(t);
      t.open();
      await drawn();
      assert.notEqual(t.windows()[0], first);
      assert.equal(t.log().match(/nervedeck_app_lib::window\] The window is open/g).length, 2, "its log lines are in the app's log");
      assert.ok(!/ (ERROR|WARN) +ui/.test(t.log()), "the page complained");
    },
  },

  /// The same for the window GPUI draws.
  window_gpui: {
    env: { NERVEDECK_WINDOW: "gpui" },
    mouse: true,
    setup({ write }) {
      const profile = (type) => ([id, name, icon, tags]) => ({ id, name, icon, type, tags, show_labels: true, slices: [] });
      write("icons/imports/red.svg", '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="5" fill="#e11"/></svg>');
      write("deck_profiles.json", [
        ...[["a", "Everyday", "layout-dashboard"], ["b", "Coding", "square-terminal", ["work"]], ["c", "Meetings", "mic", ["work"]]].map(profile("grid")),
        ...[["d", "Quick actions", "sparkles"], ["e", "A picture", "imports/red.svg"]].map(profile("radial")),
        ...[["f", "A layout nobody has", "radio"]].map(profile("com.example.gone:keys")),
      ]);
    },
    async steps(t) {
      await t.menu.next("attach");
      const red = (colours) => colours["238,17,17"] > 100;
      const opened = (n) => t.until(`window ${n}`, () => t.log().split("nervedeck_ui] The window is open").length === n + 1, 10_000);
      t.open();
      await opened(1);
      await t.shows("first", red);
      const [first] = t.windows();

      // Behind another window, and then in front of it again.
      const over = await t.under();
      t.poke("click 650 500"); // the desktop protects the window the user is in
      const lost = () => over.all().filter((e) => e.what === "focus" && !e.on).length;
      const before = lost();
      t.open();
      await t.until("our window in front", () => lost() > before);
      assert.deepEqual(t.windows(), [first]);
      over.close();

      // Another profile with the mouse, another page with the keyboard (Ctrl+2).
      t.poke("click 120 419");
      const picked = await t.shows("picked", red);
      t.poke("key ctrl+3");
      await t.shows("devices", (colours) => !red(colours));
      assert.ok(picked);

      process.kill(first, "SIGKILL");
      await t.until("the app to notice", () => t.log().includes("The window ended by itself"));
      t.open();
      await opened(2);
      await t.shows("second", red);

      // Closed by the user, it stays closed.
      t.poke("click 1252 137");
      await t.until("no window", () => !t.windows().length);
      await t.sleep(300);
      assert.deepEqual(t.windows(), []);
      assert.equal(t.log().split("The window ended by itself").length, 2, "closing is no crash");
    },
  },

  /// However it is started, ended or restarted, there is one app with one window at most.
  one_app: {
    async steps(t) {
      const both = () => [t.start(), t.start()];
      const windows = (n) => t.until(`window ${n}`, () => t.log().split("The window is open").length === n + 1);
      const [first] = t.apps();
      const attach = () => t.menu.next("attach");
      await attach();
      let two = both();
      await t.until("both to hand over", () => two.every((s) => s.ended === 0));
      await windows(1);
      await t.sleep(300); // the second start's request too
      assert.deepEqual([t.apps(), t.windows().length], [[first], 1]);

      // A second login start is not a request to see it.
      const [window] = t.windows();
      process.kill(window);
      await t.until("no window", () => !t.windows().length);
      const login = t.start("--autostart");
      await t.until("it to go again", () => login.ended === 0);
      await t.sleep(200);
      assert.deepEqual(t.windows(), []);

      // The tray icon opens the window, and quits.
      t.tray();
      await windows(2);
      t.tray("Quit");
      const next = t.start();
      await t.until("the old app's end", () => !t.apps().includes(first));
      await attach();
      assert.deepEqual(t.apps(), [next.pid], "a start while it quits is the next app");
      await opens(t);

      // After a crash, with its lock and socket still lying around.
      process.kill(next.pid, "SIGKILL");
      await t.until("the crash", () => next.ended !== null);
      two = both();
      await attach();
      await t.until("one to stay", () => two.filter((s) => s.ended === 0).length === 1);
      const [now] = t.apps();
      assert.deepEqual([t.apps(), t.windows().length], [[two.find((s) => s.ended === null).pid], 1]);

      // After an update: the same process, everything else new.
      const [before] = t.windows();
      const plugins = t.log().match(/Plugin 'oa-com-nervedeck-radial' started/g).length;
      execFileSync("python3", ["-c", `import socket, glob; s = socket.socket(socket.AF_UNIX); s.connect(glob.glob("${t.E2E}/run/nervedeck*/app.sock")[0]); s.send(b"restart\\n")`]);
      await attach();
      await t.until("a new window", () => t.windows().length === 1 && t.windows()[0] !== before);
      assert.deepEqual(t.apps(), [now]);
      assert.equal(t.log().match(/Plugin 'oa-com-nervedeck-radial' started/g).length, plugins + 1);
      assert.doesNotMatch(execFileSync("ps", ["-eo", "stat,args"], { encoding: "utf8" }), /^Z.*(node|nervedeck|radial)/m, "nothing of the old one is left");
      await opens(t);
    },
  },

  /// Slow is fine up to a point; an opening that is over is refused.
  late: {
    async steps(t) {
      await t.menu.next("attach");
      t.mode("late");
      t.overlay();
      assert.equal((await t.menu.next("deck_view_open")).ok, true, "1.2 s is in time");
      t.overlay("--overlay-close");
      await t.menu.next("deck_view_close");
      t.overlay();
      await t.menu.next("summon");
      t.overlay("--overlay-close");
      const open = await t.menu.next("deck_view_open");
      assert.equal(open.ok, false, "closed before it had opened");
      assert.match(open.error, /over/);
    },
  },

  /// Hold to open: the release chooses, also when it comes before the menu has opened.
  hold: {
    setup({ dir, write }) {
      write("deck_profiles.json", [{ id: "ring", name: "Ring", type: "radial", show_labels: true, slices: [writes(dir, "r0", "zero"), writes(dir, "r1", "one")] }]);
    },
    async steps(t) {
      await t.menu.next("attach");
      t.mode("hold 1");
      t.overlay("--overlay-down");
      const { payload } = await t.menu.next("summon");
      assert.equal(payload.hold, true);
      await t.menu.next("deck_view_open");
      assert.deepEqual(ran(t), [], "nothing runs while it is held");
      t.overlay("--overlay-up");
      assert.equal((await t.menu.next("trigger-up")).payload.session, payload.session);
      await t.until("the chosen key", () => ran(t).at(-1) === "one");
      await t.menu.next("deck_view_close");

      t.mode("late");
      t.overlay("--overlay-down");
      t.overlay("--overlay-up");
      const late = await t.menu.next("trigger-up");
      assert.equal((await t.menu.next("deck_view_open")).params.session, late.payload.session);
      t.overlay("--overlay-close");
      await t.menu.next("deck_view_close");
      assert.deepEqual(ran(t), ["one"]);
    },
  },

  crash: {
    async steps(t) {
      const first = await t.menu.next("attach");
      t.mode("crash");
      t.overlay();
      await t.menu.next("summon");
      assert.notEqual((await t.menu.next("attach")).pid, first.pid, "it was started again");
      await opens(t);
    },
  },

  hang_on_summon: {
    async steps(t) {
      const first = await t.menu.next("attach");
      t.mode("hang");
      t.overlay();
      const { at } = await t.menu.next("summon");
      const again = await t.menu.next("attach");
      assert.notEqual(again.pid, first.pid);
      assert.ok(again.at - at > 1400, `it had its time to answer: ${again.at - at} ms`);
      await opens(t);
    },
  },

  hang_on_dismiss: {
    async steps(t) {
      const first = await t.menu.next("attach");
      t.mode("ignore");
      t.overlay();
      await t.menu.next("deck_view_open");
      t.overlay("--overlay-close");
      await t.menu.next("dismiss");
      assert.notEqual((await t.menu.next("attach")).pid, first.pid, "its window would have stayed on the screen");
      await opens(t);
    },
  },

  /// The overlay of 0.6 becomes rings: the owner's two shapes, their shortcut, and what assistants may see.
  old_overlay: {
    setup({ dir, write }) {
      const profile = (id, name, items, more = {}) => ({ id, name, icon: "sparkles", keybind: null, auto_open: null, placement: { mode: "cursor" }, anchored: false, hover_mode: false, items, ...more });
      const list = [
        profile("one", "One", [writes(dir, "a", "first")]),
        profile("many", "Many", [...[0, 1, 2, 3, 4].map((n) => writes(dir, `k${n}`, `key${n}`)), dial("d0"), dial("d1")], { assistant: true }),
      ];
      for (const p of list) write(`overlay/profiles/${p.id}.json`, p);
      write("overlay/index.json", {
        default_profile: "one", global_keybind: { device: "keyboard", inputs: ["k:17", "k:16", "k:88"], label: "Ctrl + Shift + X", mode: "hold" },
        profiles: list.map(({ id, name, icon, keybind, auto_open, assistant = null }) => ({ id, name, icon, keybind, auto_open, assistant })),
      });
    },
    async steps(t) {
      await t.menu.next("attach");
      const [device] = t.json("plugin-devices.json");
      assert.deepEqual([device.keybind.inputs, device.keybind.mode, device.deck_default], [["k:17", "k:16", "k:88"], "hold", "one"]);
      const rings = t.json("deck_profiles.json").filter((p) => p.type === "radial");
      assert.deepEqual(rings.map((p) => p.id), ["one", "many"], "and no sample ring next to them");
      assert.ok(existsSync(join(t.home, "overlay/profiles/many.json")), "the old files stay");

      t.mode("choose 0");
      t.overlay();
      await t.until("the default profile's key", () => ran(t).at(-1) === "first");
      await t.menu.next("deck_view_close");
      t.mode("choose 2");
      t.overlay("--overlay", "--profile=many");
      const { view } = await t.menu.next("deck_view_open");
      assert.deepEqual(titles(view), ["key0", "key1", "key2", "key3", "key4", "Volume", "Volume", ""]);
      await t.until("another profile's key", () => ran(t).at(-1) === "key2");
      await t.menu.next("deck_view_close");

      assert.deepEqual(t.mcp("list_profiles").map((p) => p.id), ["many"], "assistants see what was opened to them");
      assert.equal(t.mcp("list_items", { profile_id: "many" }).length, 7);
      assert.match(t.mcp("open_overlay", { profile_id: "one" }).error, /not open to AI assistants/);
      t.mcp("run_item", { profile_id: "many", item_id: "k4" });
      await t.until("the assistant's key", () => ran(t).at(-1) === "key4");
      t.mode("stay");
      t.mcp("open_overlay", { profile_id: "many" });
      assert.equal((await t.menu.next("deck_view_open")).view.profile, "many");
      t.mcp("close_overlay");
      await t.menu.next("deck_view_close");
      assert.equal(ran(t).length, 3, "nothing ran twice");
    },
  },

  /// Hardware next to a menu: always on, its keys run, its background is the picture chosen for it.
  deck: {
    setup({ dir, write, plugin }) {
      plugin("com.example.deck", "Fake Deck", { Devices: { Layouts: [{ id: "keys3x2", label: "Mini", matrix: [["key", "key", "key"], ["key", "key", "key"]], screen: { w: 320, h: 240 } }] } });
      const type = "oa-com-example-deck:keys3x2";
      write("plugin-devices.json", [{ id: "oa-com-example-deck:deck", plugin: "oa-com-example-deck", device_id: "deck", profile_type: type, label: "Fake Deck", enabled: true, background: JPEG_HASH }]);
      write(`device_backgrounds/${JPEG_HASH}.jpg`, JPEG);
      write("deck_profiles.json", [{ id: "hw", name: "Hardware", type, show_labels: true, slices: [writes(dir, "h0", "deck")] }]);
    },
    async steps(t) {
      await t.menu.next("attach");
      assert.equal((await t.deck.next("deck_view_open")).view.profile, "hw");
      await t.until("the deck's key", () => ran(t).at(-1) === "deck");
      const background = await t.until("its background", () => t.deck.all().find((e) => e.what === "background"));
      assert.deepEqual([background.payload, background.assets], [{ full: { id: JPEG_HASH }, strip: null }, [JPEG_HASH]]);
      await opens(t);
      assert.equal(t.menu.all().find((e) => e.what === "deck_view_open").view.profiles.some((p) => p.id === "hw"), false, "a menu only shows rings");
    },
  },

  /// A phone that does not say what it shows, with and without dark mode on the PC: the look it is told and its icons
  /// change together.
  phone: {
    setup: paired,
    async steps(t) {
      await t.menu.next("attach");
      const phone = t.phone(readFileSync(join(t.home, "phone-key"), "utf8"));
      const theme = await phone.next("its look", (e) => e.event === "theme");
      assert.deepEqual([theme.payload.id, theme.payload.background], ["nervedeck-dark", JPEG_HASH]);
      await t.until("its picture", () => phone.got.some((e) => e.asset === JPEG_HASH));

      phone.send("deck_view_open", { cols: 4, rows: 2 });
      const { answer } = await phone.next("its deck", (e) => e.answer);
      const view = answer.view ?? answer;
      assert.deepEqual([view.profile, view.profiles.map((p) => p.id), titles(view)[0]], ["grid", ["grid"], "phone"], "a phone is not offered the menu's ring");
      for (const event of ["keyDown", "keyUp"]) phone.send("deck_view_intent", { event, payload: { coordinates: { column: 0, row: 0 } } });
      await t.until("the phone's key", () => ran(t).at(-1) === "phone");

      t.system(false);
      assert.equal((await phone.next("the light look", (e) => e.event === "theme")).payload.id, "nervedeck-light");
      const light = await phone.next("its deck in dark ink", (e) => e.event === "deck-view" && icons(e.payload.view ?? e.payload)[0] !== icons(view)[0]);
      assert.equal(icons(light.payload.view ?? light.payload).length, icons(view).length);
      t.system(true);
      assert.equal((await phone.next("the dark look", (e) => e.event === "theme")).payload.id, "nervedeck-dark");
      await phone.next("its deck in light ink again", (e) => e.event === "deck-view" && icons(e.payload.view ?? e.payload)[0] === icons(view)[0]);
      phone.close();
    },
  },

  /// A phone that says it is dark or light: its icons follow the phone and not the PC.
  phone_mode: {
    setup: paired,
    async steps(t) {
      await t.menu.next("attach");
      const phone = t.phone(readFileSync(join(t.home, "phone-key"), "utf8"));
      const look = async (id) => assert.equal((await phone.next(`the PC is ${id}`, (e) => e.event === "theme")).payload.id, `nervedeck-${id}`);
      /// The deck in the answer to a command, its icons and whether the phone has the image of each.
      const deck = async (cmd, params) => {
        phone.send(cmd, params);
        const { answer, error } = await phone.next(`${cmd} ${JSON.stringify(params)}`, (e) => e.answer || e.error);
        assert.equal(error, undefined);
        const view = answer.view ?? answer;
        assert.ok(icons(view).length, "there are icons");
        // The fake phone says the answer first, and then the images that came with it.
        await t.until("every image", () => icons(view).every((id) => phone.got.some((e) => e.asset === id)));
        return { rev: view.rev, icon: icons(view)[0], profile: view.profiles[0].icon.id };
      };
      const says = (appearance) => deck("deck_view_intent", { intent: "set_appearance", appearance });
      const unasked = () => phone.got.filter((e) => e.event === "deck-view").length;
      await look("dark");

      const dark = await deck("deck_view_open", { cols: 4, rows: 2 });
      const light = await deck("deck_view_open", { cols: 4, rows: 2, appearance: "light" });
      assert.ok(light.icon !== dark.icon && light.profile !== dark.profile, "a light phone of a dark PC: other ink, on keys and profiles");

      await t.system(false);
      await look("light");
      await t.system(true);
      await look("dark");
      assert.deepEqual([await says("light"), unasked()], [light, 0], "the PC's mode is not the phone's: the same view, nothing sent");

      const turned = await says("dark");
      assert.deepEqual([turned.icon, turned.profile], [dark.icon, dark.profile], "the phone turned dark");
      await t.system(false);
      await look("light");
      assert.deepEqual([await says("dark"), unasked()], [turned, 0], "a dark phone of a light PC");

      assert.equal((await says("purple")).icon, light.icon, "a mode nobody knows: the PC's");
      assert.equal((await deck("deck_view_open", { cols: 4, rows: 2 })).icon, light.icon, "a new opening that says nothing: the PC's");
      phone.close();
    },
  },
};
