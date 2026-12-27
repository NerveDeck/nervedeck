// The scenarios of run.mjs with the devices, in the window GPUI draws: how they are set up, and how a phone is paired.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const AWAY = "move 120 850", ENTER = "key 28", TAB = "key 15", ALL = "key ctrl+30", ABC = "key 30 key 48 key 46";
const PAGE = "click 153 138", PAIR = "120 183", PHONE = "120 267", OLD = "120 303", DECK = "120 387", MENU = "120 471";
/// The first line of the settings of a device of a plugin, or the name of a phone.
const FIRST = "1000 182", NAME = "1105 215";
/// In the lowest notice.
const REVIEW = "1189 827";
const LAYOUT = { id: "plus", label: "Plus", matrix: [["key", "key", "key", "key"], ["key", "key", "key", "key"], ["strip", "strip", "strip", "strip"], ["dial", "dial", "dial", "dial"]], screen: { w: 800, h: 480 }, strip: { w: 800, h: 100 } };
const any = () => true, drawn = (colours) => Object.keys(colours).length > 50;

/// Two phones, one of which has never said how big it is, a Stream Deck that is new, and the menu.
function setup(appearance) {
  return ({ dir, write, settings, plugin, phone }) => {
    settings({ appearance });
    plugin("com.example.deck", "Fake Deck", { Devices: { Layouts: [LAYOUT] } });
    const [key, first, second, host] = [0, 1, 2, 3].map(() => JSON.parse(execFileSync(phone, ["key"], { encoding: "utf8" })));
    write("phone-key", key.private);
    write("first-key", first.private);
    write("second-key", second.private);
    write("link-key", host.private);
    write("approved-clients.json", [
      { id: "p1", token: "", public_key: key.public, label: "Fake phone", approved_at: "1766836800", phone_id: "fake-phone-0001", screen: { width: 412, height: 915 } },
      { id: "p2", token: "", public_key: "x", label: "Old phone", approved_at: "1700000000", phone_id: "fake-phone-0002" },
    ]);
    const profile = (id, name, type) => ({ id, name, icon: "radio", type, show_labels: true, slices: [] });
    write("deck_profiles.json", [profile("day", "Everyday", "grid"), profile("code", "Coding", "grid"), profile("ring", "Quick actions", "radial"), profile("stream", "Streaming", "oa-com-example-deck:plus")]);
    // Red on the left and green on the right.
    execFileSync("python3", ["-c", `from PIL import Image; i = Image.new("RGB", (900, 600), (238, 17, 17)); i.paste((17, 200, 17), (450, 0, 900, 600)); i.save("${dir}/photo.png")`]);
  };
}

const keyOf = (t, name) => readFileSync(join(t.home, `${name}-key`), "utf8");
const phones = (t) => t.json("approved-clients.json");
const saved = (t, what, test) => t.until(what, () => { try { return test(); } catch { return false; } });
const start = async (t) => {
  await t.menu.next("attach");
  await t.deck.next("attach");
  const phone = t.phone(keyOf(t, "phone"));
  await phone.next("the PC", (e) => e.connected);
  t.open();
  t.poke(AWAY);
  await t.shows("first", drawn);
  t.poke(`${PAGE} ${AWAY} wait 400`);
  return phone;
};

export const devices = {
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup: setup("dark"),
  async steps(t) {
    const files = await t.files();
    const phone = await start(t);
    await t.shows("phone", any);
    files.pick(`${t.E2E}/photo.png`);
    t.poke(`click 610 593 ${AWAY}`);
    await files.next("OpenFile");
    // It is cut to the phone's shape, so both colours are left, and the phone gets it.
    await saved(t, "the picture", () => phones(t)[0].background);
    await t.until("the picture on the phone", () => phone.got.some((e) => e.asset === phones(t)[0].background));
    t.poke(`click ${NAME} ${ALL} ${ABC} ${TAB}`);
    await saved(t, "the name", () => phones(t)[0].label === "abc");
    // Only one profile.
    t.poke(`click 1000 257 wait 300 click 994 324 ${AWAY}`);
    await saved(t, "the one profile", () => phones(t)[0].deck_profiles.join() === "code");
    await t.shows("set", any);

    const deck = () => t.json("plugin-devices.json").find((d) => d.plugin === "oa-com-example-deck");
    t.poke(`click ${DECK} wait 200 click ${FIRST} ${AWAY}`);
    await saved(t, "the deck is on", () => deck().enabled);
    await t.deck.next("deck_view_open").catch(() => {});
    t.poke("click 610 527");
    await files.next("OpenFile");
    await saved(t, "its picture", () => deck().background);
    await t.shows("deck", any);
    t.poke(`click ${MENU} ${AWAY} wait 200`);
    await t.shows("menu", any);
    t.poke(`click 1154 358 ${AWAY}`);
    await saved(t, "the menu opens while it is held", () => t.json("plugin-devices.json").find((d) => d.keybind).keybind.mode === "hold");

    t.poke(`click ${OLD} wait 200 click 1105 842 wait 500`);
    await t.shows("question", any);
    t.poke(`${TAB} ${ENTER} ${AWAY}`);
    await saved(t, "one phone", () => phones(t).length === 1);
    await t.shows("forgotten", any);
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};

export const devices_light = { ...devices, setup: setup("light") };

/// Two phones ask, one that shows a code and one that has scanned it. Then phones may not find this PC any more.
export const devices_pair = {
  ...devices,
  network: true,
  async steps(t) {
    const paired = await start(t);
    t.poke(`click ${PAIR} ${AWAY} wait 400`);
    await t.shows("code", drawn);
    // Back among the profiles: a notice leads here.
    t.poke(`click 80 138 ${AWAY}`);
    const first = t.phone(keyOf(t, "first"), { name: "Galaxy" });
    const { code } = await first.next("its code", (e) => e.pending);
    assert.match(code, /^\d{6}$/);
    t.poke("wait 500");
    await t.shows("notice", any);
    const second = t.phone(keyOf(t, "second"), { name: "Fold", scanned: true, at: "192.168.77.5" });
    await second.next("nobody has let it in", (e) => e.pending);
    t.poke("wait 500");
    await t.shows("both", any);
    t.poke(`click ${REVIEW} ${AWAY} wait 500`);
    await t.shows("asking", any);
    // The first is let in. The page stays, as the other still asks.
    t.poke(`click 1048 316 ${AWAY}`);
    await first.next("it is let in", (e) => e.connected);
    await saved(t, "it is kept", () => phones(t).some((p) => p.label === "Galaxy"));
    t.poke("wait 500");
    await t.shows("one_asks", any);
    t.poke(`click 978 362 ${AWAY}`);
    await second.next("it isn't let in", (e) => e.refused);
    assert.ok(!phones(t).some((p) => p.label === "Fold"));
    // Nobody finds this PC any more, and who was connected isn't.
    t.poke(`wait 300 click 1133 178 ${AWAY}`);
    for (const phone of [paired, first]) await phone.next("it is cut off", (e) => e.closed);
    t.poke("wait 500");
    await t.shows("off", any);
    // Back on: the phones that are known come in again.
    t.poke(`click 1133 178 ${AWAY}`);
    const again = await t.until("phone remote is back", () => { try { return t.phone(keyOf(t, "first"), { name: "Galaxy" }); } catch { return null; } });
    await again.next("it is still let in", (e) => e.connected);
    t.poke("wait 500");
    await t.shows("back", any);
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};
