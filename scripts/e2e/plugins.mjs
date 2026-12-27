// The scenarios of run.mjs with the plugins, in the window GPUI draws: a registry of their own to install from.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";

const AWAY = "move 120 850", PAGE = "key ctrl+4";
const PORT = 8099, BASE = `http://127.0.0.1:${PORT}/`;
const ESC = "key 1", ENTER = "key 28", TAB = "key 15", DOWN = "key 108";
const DISCOVER = "120 183", UPDATES = "120 219", COMMUNITY = "120 255", INSTALLED = "120 375", ADD = "226 303", CLOSE = "1251 137";
/// The first card, the button of the sixth, and those of the page of a plugin.
const STUDIO = "440 350", GET_BROKEN = "1211 433", GET_COUNTER = "557 296", GET = "935 178", LOG = "438 310", REMOVE = "1105 851", UPDATE_ALL = "1212 178", RETRY = "313 305";
const any = () => true, drawn = (colours) => Object.keys(colours).length > 50;
/// The icon of Studio, that of Lamps, and that of the older Lamps.
const old = (colours) => colours["138,90,43"] > 100, studio = (colours) => colours["124,92,255"] > 100, lamps = (colours, least = 100) => colours["245,165,36"] > least;

/// What the registry has: name, colour, version, tags, and what else is said of it.
const PLUGINS = [
  ["Studio", "#7c5cff", "1.2.0", ["Streaming", "Video"], { summary: "Scenes, sources and recording of your studio, from any key or dial.", featured: true }],
  ["Lamps", "#f5a524", "2.0.0", ["Smart home"], { summary: "Turn lamps on and off, dim them, and set their colour." }],
  ["Jukebox", "#17c964", "1.0.0", ["Music"], { summary: "Play, pause, skip, and see what plays now with its cover." }],
  ["Meetings", "#006fee", "3.1.0", ["Work"], { summary: "Mute, camera, raise a hand and leave, whatever the meeting app is.", featured: true }],
  ["Weather", "#38bdf8", "1.0.2", ["Information"], { summary: "The weather where you are." }],
  ["Broken", "#f31260", "1.0.0", ["Work"], { summary: "Its download isn't what the registry says." }],
  ["Mixer", "#9353d3", "0.9.0", ["Music", "Streaming"], { summary: "The volume of each app on a dial, with its meter." }],
  ["Timers", "#71717a", "1.4.0", ["Work", "Information"], { summary: "Count down, count up, and be told when it is time." }],
];
const uuid = (name) => `com.example.${name.toLowerCase()}`, id = (name) => `oa-com-example-${name.toLowerCase()}`;
const README = (name) => `# ${name}\n\nWhat **${name}** does, and how it is set up:\n\n1. Install it.\n2. Put one of its actions on a key.\n\n\`\`\`\n${name.toLowerCase()} --help\n\`\`\`\n\nMore is on [its page](https://example.com).\n`;

/// A plugin's folder: it says hello and stays.
function folder(to, name, colour, version) {
  mkdirSync(to, { recursive: true });
  const icon = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><rect width="48" height="48" rx="11" fill="${colour}"/><circle cx="24" cy="24" r="10" fill="white"/></svg>`;
  writeFileSync(join(to, "icon.svg"), icon);
  writeFileSync(join(to, "readme.md"), README(name));
  writeFileSync(join(to, "run.cjs"), `const arg = (name) => process.argv[process.argv.indexOf(name) + 1];
const socket = new WebSocket("ws://127.0.0.1:" + arg("-port"));
socket.onopen = () => { socket.send(JSON.stringify({ event: arg("-registerEvent"), uuid: arg("-pluginUUID") })); console.error("${name} ${version} is here"); };
socket.onclose = () => process.exit(0);\n`);
  const action = (what) => ({ UUID: `${uuid(name)}.${what.toLowerCase()}`, Name: what, Icon: "icon", States: [{ Image: "icon" }] });
  writeFileSync(join(to, "manifest.json"), JSON.stringify({
    UUID: uuid(name), Name: name, Version: `${version}.0`, Author: "Example", Description: "For scripts/e2e", Icon: "icon", SDKVersion: 2, CodePath: "run.cjs",
    OS: [{ Platform: "linux", MinimumVersion: "1" }], Software: { MinimumVersion: "6.4" }, Actions: [action("Start"), action("Stop"), { ...action("Level"), Controllers: ["Encoder"] }],
  }));
  return { icon, entry: { id: id(name), name, dir: to } };
}

/// The registry's files, and two plugins that are installed: the older one of Lamps, with another icon, and Weather as
/// it is.
function setup(appearance) {
  return ({ dir, home, settings, plugins }) => {
    settings({ appearance, developer_mode: appearance === "light" });
    const files = join(dir, "registry");
    const index = PLUGINS.map(([name, colour, version, tags, more]) => {
      const at = join(files, "plugins", name.toLowerCase());
      const { icon } = folder(join(at, "package"), name, colour, version);
      writeFileSync(join(at, "icon.svg"), icon);
      writeFileSync(join(at, "readme.md"), README(name));
      execFileSync("python3", ["-c", "import shutil, sys; shutil.make_archive(sys.argv[1], 'zip', sys.argv[2])", join(at, "it"), join(at, "package")]);
      const sha256 = createHash("sha256").update(name === "Broken" ? "else" : readFileSync(join(at, "it.zip"))).digest("hex");
      const url = `${BASE}plugins/${name.toLowerCase()}`;
      return { id: name.toLowerCase(), uuid: uuid(name), name, author: "Example", tags, iconUrl: `${url}/icon.svg`, repository: "https://example.com", ...more, latest: { version, readmeUrl: `${url}/readme.md`, platforms: { linux: { url: `${url}/it.zip`, sha256 } } } };
    });
    writeFileSync(join(files, "plugins/index.json"), JSON.stringify({ plugins: index }));
    // The community has one with a package, and more that are only there to be seen.
    folder(join(files, "counter"), "Counter", "#e4572e", "0.3.0");
    execFileSync("python3", ["-c", "import shutil, sys; shutil.make_archive(sys.argv[1], 'zip', sys.argv[1])", join(files, "counter")]);
    const foreign = (name, description, more) => [uuid(name), { name, author: "Someone", description, repository: "https://example.com/it", ...more }];
    writeFileSync(join(files, "catalogue.json"), JSON.stringify(Object.fromEntries([
      foreign("Counter", "Counts up, and back to nothing when it is held.", { download_url: `${BASE}counter.zip` }),
      ...Array.from({ length: 40 }, (_, n) => foreign(`Sample ${n + 1}`, "One of many.")),
    ])));
    folder(join(dir, "mine.sdPlugin"), "Mine", "#0ea5e9", "0.0.1");
    for (const [name, version] of [["Lamps", "1.0.0"], ["Weather", "1.0.2"]]) {
      plugins.push({ ...folder(join(home, "plugins", id(name)), name, version === "1.0.0" ? "#8a5a2b" : PLUGINS.find(([is]) => is === name)[1], version).entry, unpacked: false });
    }
  };
}

/// The registry on the web of this sandbox.
async function registry(t) {
  const asked = [];
  const server = createServer((request, answer) => {
    asked.push(request.url);
    const file = join(t.E2E, "registry", request.url);
    if (!existsSync(file)) return answer.writeHead(404).end();
    answer.end(readFileSync(file));
  });
  await new Promise((done) => server.listen(PORT, "127.0.0.1", done));
  return { asked, close: () => new Promise((done) => { server.closeAllConnections(); server.close(done); }) };
}

const env = { NERVEDECK_WINDOW: "gpui", NERVEDECK_REGISTRY: BASE };

export const plugins = {
  env,
  mouse: true,
  setup: setup("dark"),
  async steps(t) {
    const web = await registry(t);
    const installed = () => t.json("plugin-registry.json").map((plugin) => plugin.id);
    const version = (name) => JSON.parse(readFileSync(join(t.home, "plugins", id(name), "manifest.json"), "utf8")).Version;
    const folders = () => readdirSync(join(t.home, "plugins")).sort();
    t.open();
    t.poke(AWAY);
    await t.shows("first", drawn);
    t.poke(`${PAGE} wait 600`);
    await t.shows("discover", studio);

    // From its page.
    t.poke(`click ${STUDIO} ${AWAY}`);
    await t.shows("page", (colours) => studio(colours) && !lamps(colours, 500));
    t.poke(`click ${GET} ${AWAY}`);
    await t.until("Studio is installed", () => installed().includes(id("Studio")));
    await t.shows("installed", studio);
    // Its log says that it runs.
    t.poke(`click ${LOG} ${AWAY}`);
    await t.until("Studio says hello", () => readFileSync(join(t.home, "plugin-data", id("Studio"), "log.txt"), "utf8").includes("Studio 1.2.0 is here"));
    await t.shows("log", any);
    t.poke(`${ESC} wait 300`);
    await t.shows("again", studio);

    t.poke(`click ${UPDATES} ${AWAY} wait 200`);
    await t.shows("updates", (colours) => old(colours) && !lamps(colours));
    assert.equal(version("Lamps"), "1.0.0.0");
    t.poke(`click ${UPDATE_ALL} ${AWAY}`);
    await t.until("Lamps is updated", () => version("Lamps") === "2.0.0.0");
    await t.shows("updated", (colours) => lamps(colours) && !old(colours));

    t.poke(`click ${INSTALLED} ${AWAY} wait 200`);
    await t.shows("lamps", lamps);
    t.poke(`click ${REMOVE} ${AWAY} wait 400`);
    await t.shows("question", any);
    t.poke(`${TAB} ${ENTER}`);
    await t.until("Lamps is gone", () => !installed().includes(id("Lamps")) && !folders().includes(id("Lamps")));

    // One that isn't what the registry says leaves nothing behind.
    const before = folders();
    t.poke(`click ${DISCOVER} ${AWAY} wait 200`);
    await t.shows("without", studio);
    t.poke(`click ${GET_BROKEN} ${AWAY}`);
    await t.until("Broken is refused", () => web.asked.includes("/plugins/broken/it.zip"));
    await t.sleep(300);
    await t.shows("broken", studio);
    assert.deepEqual([installed().includes(id("Broken")), folders()], [false, before]);

    // One of the community's, after a question.
    t.poke(`click ${COMMUNITY} ${AWAY} wait 200`);
    await t.shows("community", any);
    t.poke(`click ${GET_COUNTER} ${AWAY} wait 400`);
    await t.shows("trust", any);
    assert.ok(!installed().includes(id("Counter")));
    t.poke(`${TAB} ${ENTER}`);
    await t.until("Counter is installed", () => installed().includes(id("Counter")));
    await t.shows("counter", (colours) => colours["228,87,46"] > 100);

    // Without the registry what is installed is still there.
    await web.close();
    t.poke(`${PAGE} wait 300 click ${CLOSE}`);
    await t.until("the window is closed", () => t.windows().length === 0);
    t.open();
    t.poke(AWAY);
    await t.shows("second", drawn);
    t.poke(`${PAGE} wait 600`);
    await t.shows("offline", any);
    await registry(t);
    t.poke(`click ${RETRY} ${AWAY}`);
    // It isn't installed any more, so only its card has its colour.
    await t.shows("back", lamps);
  },
};

export const plugins_light = {
  env,
  mouse: true,
  setup: setup("light"),
  async steps(t) {
    await registry(t);
    t.open();
    t.poke(AWAY);
    await t.shows("first", drawn);
    t.poke(`${PAGE} wait 600`);
    await t.shows("discover", studio);
    // Who makes plugins loads one from its folder.
    const files = await t.files();
    files.pick(join(t.E2E, "mine.sdPlugin"));
    t.poke(`click ${ADD} ${AWAY} wait 300`);
    await t.shows("add", any);
    t.poke(`${DOWN} ${DOWN} ${ENTER}`);
    await files.next("OpenFile");
    await t.until("Mine is there", () => t.json("plugin-registry.json").some((plugin) => plugin.id === id("Mine") && plugin.unpacked));
    await t.shows("mine", (colours) => colours["14,165,233"] > 1000);
    t.poke(`click ${COMMUNITY} ${AWAY} wait 200`);
    await t.shows("community", any);
  },
};
