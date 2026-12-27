// Inside a scenario's sandbox (see run.mjs): starts the app, runs the scenario's steps, ends the app.
import { execFileSync, spawn } from "node:child_process";
import { existsSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { scenarios } from "./scenarios.mjs";

const { E2E, E2E_APP: app, E2E_PHONE } = process.env;
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function until(what, test, ms = 6000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(20)) {
    const found = await test();
    if (found) return found;
  }
  throw new Error(`waited ${ms} ms for ${what}`);
}

/// What a fake plugin's device (or the window under the real menu) wrote down. `next` waits for the next entry called `what` after the last
/// one it returned.
function device(name) {
  let read = 0;
  const all = () => (existsSync(`${E2E}/${name}.jsonl`) ? readFileSync(`${E2E}/${name}.jsonl`, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l)) : []);
  return {
    all,
    next: (what, ms) => until(`${name}: ${what}`, () => {
      const list = all();
      const i = list.findIndex((e, i) => i >= read && e.what === what);
      if (i < 0) return null;
      read = i + 1;
      return list[i];
    }, ms),
  };
}

/// A phone (fake-phone/) that is paired already, or one with this `name` that asks to be. `scanned`: it knows the PC's
/// key. `at`: the address of the PC it goes to; only one phone from the same address may ask at a time.
function phone(key, { name, scanned = !name, at = "127.0.0.1" } = {}) {
  const port = readFileSync(join(process.env.NERVEDECK_HOME, "control-port.txt"), "utf8").trim();
  const child = spawn(E2E_PHONE, [`ws://${at}:${port}/ws`, key, scanned ? join(process.env.NERVEDECK_HOME, "link-key") : "-", ...(name ? [name] : [])], { stdio: ["pipe", "pipe", "inherit"] });
  const got = [];
  createInterface({ input: child.stdout }).on("line", (l) => got.push(JSON.parse(l)));
  let read = 0;
  return {
    got,
    send: (cmd, params) => child.stdin.write(`${JSON.stringify({ cmd, params })}\n`),
    next: (what, test) => until(`phone: ${what}`, () => {
      const i = got.findIndex((e, i) => i >= read && test(e));
      if (i < 0) return null;
      read = i + 1;
      return got[i];
    }),
    close: () => child.stdin.end(),
  };
}

const log = openSync(`${E2E}/host.log`, "a");
/// Its log goes where the first one's goes. `ended`: the exit code or signal, null while it runs.
function start(...args) {
  const child = spawn(app, args, { stdio: ["ignore", log, log] });
  const it = { pid: child.pid, ended: null };
  child.on("exit", (code, signal) => { it.ended = code ?? signal; });
  return it;
}
start("--autostart");
/// The process ids of this program with these arguments (a pattern).
const running = (args) => execFileSync("sh", ["-c", `pgrep -f -- '^${app}${args}$' || true`], { encoding: "utf8" }).split("\n").filter(Boolean).map(Number);

/// The real menu's own log: the SDK writes it into the plugin's folder.
const radialLog = () => {
  const file = join(process.env.NERVEDECK_HOME, "plugins/com.nervedeck.radial/logs/com.nervedeck.radial.0.log");
  return existsSync(file) ? readFileSync(file, "utf8") : "";
};

// A mouse that stays plugged in: with none, the desktop takes the pointer from every window between two pokes.
if (scenarios[process.argv[2]].real || scenarios[process.argv[2]].mouse) spawn(process.env.E2E_POKE, ["wait", "60000"], { stdio: "ignore" });

const t = {
  /// The mouse and the keyboard: poke/src/main.rs.
  poke: (what) => execFileSync(process.env.E2E_POKE, what.split(" ")),
  /// The same while the scenario goes on; to wait for its end. When it ends it lets go of every button.
  poking: (what) => new Promise((done) => spawn(process.env.E2E_POKE, what.split(" "), { stdio: "ignore" }).on("exit", done)),
  /// The window a menu is opened over, once it is there.
  async under(...args) {
    const child = spawn("python3", [join(import.meta.dirname, "under.py"), ...args], { stdio: ["ignore", log, log], env: { ...process.env, GDK_BACKEND: "wayland" } });
    const it = device("under");
    await until("the window under the menu", () => it.all().some((e) => e.what === "focus" && e.on), 8000);
    return { ...it, count: (what) => it.all().filter((e) => e.what === what).length, close: () => child.kill() };
  },
  /// The system's file dialogs (portal.py). `pick` says what the next ones answer; nothing closes them.
  async files() {
    const pick = (path = "") => writeFileSync(`${E2E}/pick`, path);
    pick();
    spawn("python3", [join(import.meta.dirname, "portal.py")], { stdio: ["ignore", log, log] });
    const portal = device("portal");
    await portal.next("ready");
    return { ...portal, pick };
  },
  kill: (name) => execFileSync("pkill", ["-KILL", "-f", name]),
  picture: (name) => execFileSync("spectacle", ["-b", "-n", "-f", "-o", `${E2E}/${name}.png`], { stdio: "ignore", env: { ...process.env, QT_QPA_PLATFORM: "wayland" } }),
  /// A picture of the screen once `test` likes its colours (`{ "r,g,b": how many points }`) and it has stopped changing.
  /// `moves`: it never does.
  async shows(name, test, moves = false) {
    const count = `from PIL import Image; import json; i = Image.open("${E2E}/${name}.png").convert("RGB"); print(json.dumps({",".join(map(str, c)): n for n, c in i.getcolors(1 << 24)}))`;
    let before;
    return until(`${name} to be drawn`, () => {
      t.picture(name);
      const now = execFileSync("python3", ["-c", count], { encoding: "utf8", maxBuffer: 1 << 26 });
      const still = moves || now === before;
      before = now;
      return still && test(JSON.parse(now)) ? JSON.parse(now) : null;
    }, 20_000);
  },
  radialLog,
  E2E, home: process.env.NERVEDECK_HOME, sleep, until, phone,
  menu: device("radial"), deck: device("deck"), dial: device("dial"),
  mode: (m) => writeFileSync(`${E2E}/mode`, m),
  open: () => execFileSync(app, []),
  start,
  apps: () => running("( --autostart)?( --show)?"),
  windows: () => running(" --window"),
  /// Click the tray icon, or an entry of its menu. There is no panel here, but the icon answers all the same.
  tray(label) {
    const bus = (...args) => execFileSync("busctl", ["--user", "--json=short", "--", ...args], { encoding: "utf8" });
    const [name] = bus("list").match(/org\.kde\.StatusNotifierItem-[0-9-]+/);
    if (!label) return bus("call", name, "/StatusNotifierItem", "org.kde.StatusNotifierItem", "Activate", "ii", "0", "0");
    const menu = [name, "/MenuBar", "com.canonical.dbusmenu"];
    const layout = JSON.parse(bus("call", ...menu, "GetLayout", "iias", "0", "-1", "0"));
    const [id] = layout.data[1][2].map((item) => item.data).find((item) => item[1].label.data === label);
    return bus("call", ...menu, "Event", "isvu", String(id), "clicked", "i", "0", "0");
  },
  /// `nervedeck-app --overlay…`, as a compositor's keybinding runs it.
  overlay: (...args) => execFileSync(app, args.length ? args : ["--overlay"]),
  mcp(tool, args = {}) {
    const input = `${JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: tool, arguments: args } })}\n`;
    const { result } = JSON.parse(execFileSync(app, ["mcp"], { input, encoding: "utf8" }));
    return result.isError ? { error: result.content[0].text } : result.structuredContent?.result ?? result.content[0].text;
  },
  /// The desktop portal's signal that the system turned dark or light.
  system: (dark) => execFileSync("gdbus", ["emit", "--session", "--object-path", "/org/freedesktop/portal/desktop", "--signal",
    "org.freedesktop.portal.Settings.SettingChanged", "org.freedesktop.appearance", "color-scheme", `<uint32 ${dark ? 1 : 2}>`]),
  json: (file) => JSON.parse(readFileSync(join(process.env.NERVEDECK_HOME, file), "utf8")),
  log: () => readFileSync(`${E2E}/host.log`, "utf8"),
};

try {
  await until("the app", () => ["Overlay commands on", "Control gateway accepting"].every((l) => t.log().includes(l)), 15000);
  await scenarios[process.argv[2]].steps(t);
  if (t.apps().length !== (scenarios[process.argv[2]].quits ? 0 : 1)) throw new Error(`${t.apps().length} apps are running`);
  if (/panicked at/.test(t.log())) throw new Error("something panicked in the app");
  // Ended without a word, as by a crash.
  for (const pid of t.apps()) process.kill(pid, "SIGKILL");
  await until("the app's window to go with it", () => running(".*").length === 0, 3000);
  console.log("PASSED");
} catch (e) {
  if (scenarios[process.argv[2]].real) t.picture("failed");
  console.log(e.stack);
} finally {
  process.exit(0);
}
