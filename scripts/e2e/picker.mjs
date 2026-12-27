// The scenario of run.mjs with the dialog an icon is picked in, in the window GPUI draws.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { crc32 } from "node:zlib";
import { LAYOUTS } from "./canvas.mjs";

/// A square of one colour, as the user would bring it.
const square = (colour) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="${colour}"/></svg>`;
/// A small red disc that is a large yellow one half of the time.
const PULSE = Buffer.from("R0lGODlhGAAYAIEAAAAAANw8HgAAAAAAACH/C05FVFNDQVBFMi4wAwEAAAAh+QQJHgAAACwAAAAAGAAYAAAIQQABCBxIsKDBgwgTKlzIsKHDhxAjSjwYoGJFiRYzQszI0SHHjw0/dmQoUiPJkhdPovRYciPIiCMnypxJs6ZNmgEBACH5BAkeAAEALAAAAAAYABgAgfq+KAAAAAAAAAAAAAhWAAMIHEiwoMGDCBMqFAigoUMACwk+nNgwIsWLCi9qRKixo8GOIAuC9DhwZEiGJjeiTEmxJMuWK186dClzZsyaEmtCzIlTpEyOLDOatHgyYgCMRpMSDAgAOw==", "base64");
/// A ZIP with these files, not compressed.
function zip(files) {
  const parts = [], index = [];
  let at = 0;
  for (const [name, text] of Object.entries(files)) {
    const data = Buffer.from(text), title = Buffer.from(name);
    // Versions, flags, method, time and date; then the checksum, both sizes and the length of the name.
    const about = Buffer.alloc(26);
    about.writeUInt16LE(20, 0);
    about.writeUInt16LE(0x21, 8);
    about.writeUInt32LE(crc32(data), 10);
    about.writeUInt32LE(data.length, 14);
    about.writeUInt32LE(data.length, 18);
    about.writeUInt16LE(title.length, 22);
    const place = Buffer.alloc(14);
    place.writeUInt32LE(at, 10);
    index.push(Buffer.from("PK\x01\x02\x14\0"), about, place, title);
    parts.push(Buffer.from("PK\x03\x04"), about, title, data);
    at += 30 + title.length + data.length;
  }
  const end = Buffer.alloc(22), listed = Buffer.concat(index), count = Object.keys(files).length;
  end.write("PK\x05\x06", "latin1");
  end.writeUInt16LE(count, 8);
  end.writeUInt16LE(count, 10);
  end.writeUInt32LE(listed.length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...parts, listed, end]);
}
const key = (id, icon, more = {}) => ({ id, label: id, icon, kind: { type: "key", plugin: "nervedeck-actions", action_type: "lock", inputs: {}, ...more } });

const GO = "371 333", RED = "530 333", ICON = "1002 257";
/// In the dialog: the user's own two icons, and the buttons for one's own and for none.
const MOVING = "412 435", OWN = "464 435", ADD = "800 752", NONE = "876 752";
const ENTER = "key 28", DOWN = "key 108", UP = "key 103", TAB = "key 15", RIGHT = "key 106", ESC = "key 1", UNDO = "key ctrl+44", MIC = "key 50 key 23 key 46";

const window = {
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
};
const any = () => true;
const icon = (t, cell) => t.json("deck_profiles.json").find((profile) => profile.id === "plus").slices[cell].icon;
const saved = (t, what, test) => t.until(what, () => { try { return test(); } catch { return false; } });
/// Open the window with a key's settings.
async function open(t) {
  await t.menu.next("attach");
  t.open();
  t.poke("move 120 700");
  await t.shows("first", (colours) => Object.keys(colours).length > 50);
  t.poke(`click 120 347 wait 300 click ${GO} move 120 700 wait 300`);
}

export const picker = {
  ...window,
  async steps(t) {
    await open(t);
    await t.shows("button", any);

    // Everything there is. An animation plays while the mouse is on it, and is at rest otherwise.
    const yellow = (colours) => colours["250,190,40"] > 200;
    t.poke(`click ${ICON} move 120 700 wait 600`);
    await t.shows("all", (colours) => colours["238,17,17"] > 1000 && !yellow(colours));
    await t.sleep(400);
    await t.shows("rest", (colours) => !yellow(colours));
    t.poke(`move ${MOVING}`);
    await t.shows("plays", yellow, true);

    // Searched, and picked without the mouse.
    t.poke(`${MIC} wait 200`);
    await t.shows("searched", any);
    t.poke(`${DOWN} ${RIGHT} wait 200`);
    await t.shows("keyboard", any);
    t.poke(ENTER);
    await saved(t, "the icon that was searched", () => icon(t, 0) === "mic-2");
    await t.shows("picked", any);
    assert.deepEqual(t.json("recent-icons.json"), ["mic-2", "mic", "packs/lava/icons/lava-3.svg", "house"]);

    // One of the user's own, and none.
    t.poke(`click ${GO} click ${ICON} wait 500 click ${OWN}`);
    await saved(t, "the user's own icon", () => icon(t, 0) === "imports/red.svg");
    // The dialog is over the key until it has faded out.
    t.poke(`wait 400 click ${RED} click ${ICON} wait 500 click ${NONE}`);
    await saved(t, "no icon", () => icon(t, 1) === null);
    await t.shows("none", any);
    // Closed, and nothing is picked.
    t.poke(`wait 400 click ${RED} click ${ICON} wait 500 ${ESC} wait 400 click ${GO} ${UNDO} ${UNDO} ${UNDO}`);
    await saved(t, "all to be undone", () => icon(t, 0) === "rocket" && icon(t, 1) === "imports/red.svg");
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};

const light = {
  ...window,
  setup(has) {
    window.setup(has);
    has.settings({ appearance: "light" });
  },
};
/// Open the icons of the first key, and the nth way to add one.
const add = (way) => `wait 400 click ${GO} click ${ICON} wait 500 click ${ADD} wait 300 ${`${DOWN} `.repeat(way)}`;

/// One's own icons.
export const picker_add = {
  ...light,
  async steps(t) {
    await open(t);
    // From a file, which is picked at once.
    const files = await t.files();
    writeFileSync(`${t.E2E}/blue.svg`, square("#11e"));
    files.pick(`${t.E2E}/blue.svg`);
    t.poke(add(1).trim());
    await t.shows("ways", any);
    t.poke(ENTER);
    await files.next("OpenFile");
    await saved(t, "the icon from the file", () => icon(t, 0) === "imports/blue.svg");
    await t.shows("from_file", (colours) => colours["17,17,238"] > 100);
    // From the clipboard: its file, its code, its address, a picture.
    const copy = (what, ...args) => execFileSync("wl-copy", args, { input: what, stdio: ["pipe", "ignore", "ignore"] });
    writeFileSync(`${t.E2E}/my sky.svg`, square("#1ee"));
    copy(`file://${t.E2E}/my%20sky.svg\n`);
    t.poke(`${add(2)}${ENTER}`);
    await saved(t, "the file that was copied", () => /^imports.my.sky.svg$/.test(icon(t, 0)));
    copy(square("#1e1"));
    t.poke(`${add(2)}${ENTER}`);
    await saved(t, "the icon that was code", () => icon(t, 0) === "imports/pasted-icon.svg");
    const server = createServer((asked, answer) => answer.writeHead(asked.url === "/pulse.gif" ? 200 : 404).end(PULSE));
    await new Promise((listens) => server.listen(0, "127.0.0.1", listens));
    const address = `http://127.0.0.1:${server.address().port}`;
    copy(`${address}/pulse.gif\n`);
    t.poke(`${add(2)}${ENTER}`);
    await saved(t, "the icon from the address", () => icon(t, 0) === "imports/pulse.gif");
    const drawn = `import io, sys; from PIL import Image; o = io.BytesIO(); Image.new("RGB", (24, 24), (250, 0, 250)).save(o, "PNG"); sys.stdout.buffer.write(o.getvalue())`;
    copy(execFileSync("python3", ["-c", drawn]), "--type", "image/png");
    t.poke(`${add(2)}${ENTER}`);
    await saved(t, "the picture", () => icon(t, 0) === "imports/pasted-icon.png");
    // One that isn't there: it says so, and nothing is picked.
    copy(`${address}/none.png`);
    t.poke(`${add(2)}${ENTER} move 120 700`);
    await t.shows("wrong", any);
    server.close();
    assert.equal(icon(t, 0), "imports/pasted-icon.png");
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};

/// Packs of icons.
export const picker_packs = {
  ...light,
  async steps(t) {
    await open(t);
    const files = await t.files();
    // A new one is shown, one of it is picked, and then it is removed.
    const pack = (name, icons) => Object.fromEntries([
      ["manifest.json", JSON.stringify({ Name: name, Author: "Grace", Version: "1.2", URL: "https://example.com" })],
      ["icons.json", JSON.stringify(icons.map((_, n) => ({ name: `${name} ${n}`, path: `${n}.svg` })))],
      ...icons.map((colour, n) => [`icons/${n}.svg`, square(colour)]),
    ].map(([file, text]) => [`any/${file}`, text]));
    writeFileSync(`${t.E2E}/ocean.zip`, zip(pack("Ocean", ["#0cc", "#08c", "#04c"])));
    files.pick(`${t.E2E}/ocean.zip`);
    t.poke(`${add(3)}${ENTER} move 120 700`);
    await files.next("OpenFile");
    await t.shows("pack", (colours) => colours["0,204,204"] > 500);
    const folder = `${t.home}/icons/packs/ocean`, sea = (colours) => colours["0,204,204"] > 500;
    assert.ok(existsSync(`${folder}/pack.json`));
    t.poke("click 405 549");
    await saved(t, "the icon of the pack", () => icon(t, 0) === "packs/ocean/icons/0.svg");
    await t.shows("from_pack", sea);
    t.poke(`wait 400 click ${GO} click ${ICON} wait 500 click 889 671 wait 300`);
    await t.shows("about_pack", any);
    t.poke(`${UP} ${ENTER} wait 500`);
    await t.shows("question", any);
    // Enter alone is Cancel.
    t.poke(`${ENTER} wait 500`);
    assert.ok(existsSync(folder));
    t.poke(`click 889 671 wait 300 ${UP} ${ENTER} wait 500 ${TAB} ${ENTER}`);
    await t.until("the pack to be gone", () => !existsSync(folder));
    await t.shows("without_pack", (colours) => !colours["0,204,204"]);
    // The key is drawn again without it.
    t.poke(`wait 300 ${ESC} wait 400`);
    await t.shows("without_icon", (colours) => !colours["0,204,204"]);
    // It comes back with the pack, on the key and beside the title, and changes with it.
    const both = (colour) => (colours) => colours[colour] > 1750;
    t.poke(`${add(3)}${ENTER}`);
    await t.shows("pack_again", sea);
    t.poke(`${ESC} wait 400`);
    await t.shows("icon_again", both("0,204,204"));
    writeFileSync(`${t.E2E}/ocean.zip`, zip(pack("Ocean", ["#c0c"])));
    t.poke(`${add(3)}${ENTER}`);
    await t.shows("pack_replaced", (colours) => colours["204,0,204"] > 500);
    t.poke(`${ESC} wait 400`);
    await t.shows("icon_replaced", (colours) => both("204,0,204")(colours) && !colours["0,204,204"]);
    assert.ok(!/ERROR nervedeck/.test(t.log()), "something went wrong");
  },
};
