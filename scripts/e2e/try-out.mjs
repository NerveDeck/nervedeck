#!/usr/bin/env node
// Does a build of the app open the real menu on this system? For CI's Windows machine, where run.mjs with its
// sandboxes can't run: it starts the app with data of its own, waits for the menu, opens and closes it twice.
//
//   node scripts/e2e/try-out.mjs <nervedeck-app> <com.nervedeck.radial.sdPlugin> <folder for logs and pictures>
//
// It is on the screen of whoever runs it, so not for a PC where NerveDeck is in use.
import { spawn, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const [app, plugin, out] = process.argv.slice(2).map((p) => resolve(p));
if (!out) throw new Error("usage: try-out.mjs <nervedeck-app> <com.nervedeck.radial.sdPlugin> <folder>");
const home = join(out, "data"), dir = join(home, "plugins", "com.nervedeck.radial");
rmSync(home, { recursive: true, force: true });
mkdirSync(home, { recursive: true });
cpSync(plugin, dir, { recursive: true });
const write = (file, data) => writeFileSync(join(home, file), JSON.stringify(data));
write("settings.json", { language: "en", start_minimized: true, terms_accepted: { version: "2026-12-19" }, onboarding_done: true, first_run_done: true, controlApi: { enabled: true } });
write("plugin-registry.json", [{ id: "oa-com-nervedeck-radial", name: "Radial Menu", dir, unpacked: true }]);

const env = { ...process.env, NERVEDECK_HOME: home, RUST_LOG: "info,zbus=warn,tracing=warn" };
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const read = (file) => (existsSync(file) ? readFileSync(file, "utf8") : "");
const logs = (folder) => (existsSync(folder) ? readdirSync(folder).sort().map((f) => read(join(folder, f))).join("") : "");
const appLog = () => logs(join(home, "logs")), radialLog = () => logs(join(dir, "logs"));
async function until(what, test, ms) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) if (await test()) return;
  throw new Error(`waited ${ms / 1000} s for ${what}`);
}
/// A tool of the local API, asked as an AI assistant would.
function ask(tool, args = {}) {
  const input = `${JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: tool, arguments: args } })}\n`;
  const { stdout, stderr } = spawnSync(app, ["mcp"], { input, env, encoding: "utf8", timeout: 15000 });
  const answer = stdout ? JSON.parse(stdout) : { error: stderr };
  if (answer.error || answer.result.isError) throw new Error(`${tool}: ${JSON.stringify(answer.error ?? answer.result.content)}`);
}
function picture(name) {
  if (process.platform !== "win32") return;
  const file = join(out, `${name}.png`).replaceAll("'", "''");
  spawnSync("powershell", ["-NoProfile", "-Command", `Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object Drawing.Bitmap $b.Width,$b.Height; [Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location,[Drawing.Point]::Empty,$b.Size); $i.Save('${file}')`], { stdio: "inherit" });
}

let said = "", host; // what the app writes outside its log: a crash
/// Starts the app and waits until the menu has started and connected.
async function start() {
  const attached = () => (appLog().match(/plugin 'oa-com-nervedeck-radial' registered/g) ?? []).length, before = attached();
  let left = null;
  host = spawn(app, ["--autostart"], { env, stdio: ["ignore", "pipe", "pipe"] });
  for (const from of [host.stdout, host.stderr]) from.on("data", (text) => { said += text; });
  host.on("exit", (code, signal) => { left = code ?? signal; });
  await until("the menu to attach", () => {
    if (left !== null) throw new Error(`the app ended by itself (${left})`);
    return attached() > before && read(join(home, "plugin-devices.json")).includes("oa-com-nervedeck-radial:radial");
  }, 30000);
  await sleep(1000);
}
const stop = async () => { const over = new Promise((done) => host.on("exit", done)); if (host.exitCode === null && host.signalCode === null) { host.kill(); await over; } await sleep(1000); };
let failed = false;
try {
  // The first start writes the ring a new user gets. It is opened to assistants, as its properties do, for `ask`.
  await start();
  await stop();
  const profiles = JSON.parse(read(join(home, "deck_profiles.json"))), ring = profiles.find((p) => p.type === "radial");
  ring.assistant = true;
  write("deck_profiles.json", profiles);
  await start();
  for (let n = 1; n <= 2; n++) {
    ask("open_overlay", { profile_id: ring.id });
    await until(`opening ${n}`, () => (radialLog().match(/on the screen/g) ?? []).length === n, 10000);
    await sleep(400);
    picture(`open-${n}`);
    ask("close_overlay");
    await sleep(3200); // the API opens a menu once in three seconds
  }
  picture("closed");
  if (/does not answer|panicked at/.test(said + appLog() + radialLog())) throw new Error("the menu or the app reported a fault");
  console.log("PASSED");
} catch (e) {
  failed = true;
  console.log(`FAILED ${e.message}`);
  picture("failed");
} finally {
  await stop();
  writeFileSync(join(out, "app.log"), `${appLog()}\n--- outside the log\n${said}`);
  writeFileSync(join(out, "menu.log"), radialLog());
  console.log(`--- the menu\n${radialLog()}\n--- the app\n${read(join(out, "app.log"))}`);
}
process.exit(failed ? 1 : 0);
