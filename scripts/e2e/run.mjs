#!/usr/bin/env node
// Runs the real app against a fake menu plugin, a fake Stream Deck and a fake phone, each scenario in a
// sandbox of its own, all at the same time. Linux, with bubblewrap and KWin.
//
//   node scripts/e2e/run.mjs [--keep] [scenario …]      builds the app first; --keep leaves the folders
//
// The scenarios called `canvas…` (canvas.mjs), `list` (list.mjs), `inspector` and `add` work in the window; `--keep` leaves the pictures.
// The scenarios called `radial…` (real.mjs) run the real menu, the plugin of the sibling checkout
// ../nervedeck-plugins, with a mouse on a hidden screen (poke/), over a window that writes down what reaches
// it (under.py, needs GTK for Python). Without that checkout they are left out.
//
// Nothing of the real desktop is touched: a sandbox has no input devices, no USB, no network, a desktop
// and a D-Bus of its own, every file outside its folder is read-only, and the real NerveDeck's data is not
// there at all. That is also its limit: with no input devices, a shortcut can't be pressed. What becomes
// of the keys is tested in on_demand.rs and nervedeck-input.
import { spawn, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { scenarios } from "./scenarios.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "../..");
const PLUGINS = resolve(ROOT, "../nervedeck-plugins");
const BIN = {
  app: join(ROOT, "target/debug/nervedeck-app"), phone: join(ROOT, "target/fake-phone/debug/fake-phone"),
  poke: join(ROOT, "target/poke/debug/poke"), radial: join(PLUGINS, "target/debug/radial"),
};
const LIMIT_S = 50;
/// Around the sandbox, which may not make it itself: a network that leads nowhere, so that phones have an address to go
/// to. The sandbox refuses to start with the right to do so, which ends here.
const NETWORK = "ip link add nd0 type veth peer name nd1 && ip addr add 192.168.77.5/24 dev nd0 && ip link set nd0 up && ip link set nd1 up && ip route add default dev nd0 && exec setpriv --inh-caps=-all --ambient-caps=-all \"$@\"";
/// A D-Bus without this PC's services. With them the app's start waits for the desktop portal, which has no
/// desktop to talk to here: 2 s as a rule, and more than 13 s now and then.
const BUS = `<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy>
</busconfig>`;

const args = process.argv.slice(2);
const keep = args.includes("--keep");
let names = args.filter((a) => !a.startsWith("--"));
for (const n of names) if (!scenarios[n]) throw new Error(`no scenario '${n}'; there are ${Object.keys(scenarios).join(", ")}`);
if (!names.length) {
  names = Object.keys(scenarios).filter((n) => !scenarios[n].real || existsSync(join(PLUGINS, "radial")));
}
const tool = (name) => ["--manifest-path", join(HERE, name, "Cargo.toml"), "--target-dir", join(ROOT, "target", name)];
const builds = [[ROOT, "-p", "nervedeck-app"], [ROOT, ...tool("fake-phone")]];
if (names.some((n) => scenarios[n].mouse || scenarios[n].real)) builds.push([ROOT, ...tool("poke")]);
if (names.some((n) => scenarios[n].real)) builds.push([PLUGINS, "-p", "radial"]);
for (const [cwd, ...build] of builds) {
  const { status, stderr } = spawnSync("cargo", ["build", "-q", ...build], { cwd, encoding: "utf8" });
  if (status !== 0) throw new Error(`the build failed\n${stderr}`);
}

if (names.includes("window")) {
  const { status, stderr } = spawnSync("npm", ["run", "build:ui"], { cwd: join(ROOT, "app"), encoding: "utf8" });
  if (status !== 0) throw new Error(`the page's build failed\n${stderr}`);
}

/// A plugin as if it had been loaded from a folder: `code` is what it runs, `Devices` or `Actions` what it has.
function plugin(dir, uuid, name, has, code = "fake-plugin.cjs") {
  const to = join(dir, "plugins", uuid);
  mkdirSync(to, { recursive: true });
  cpSync(join(HERE, code), join(to, code));
  writeFileSync(join(to, "icon.svg"), '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>');
  writeFileSync(join(to, "manifest.json"), JSON.stringify({
    UUID: uuid, Name: name, Version: "0.1.0.0", Author: "NerveDeck", Description: "For scripts/e2e", Icon: "icon", SDKVersion: 2,
    CodePath: code, CodePathLinux: code, OS: [{ Platform: "linux", MinimumVersion: "1" }], Software: { MinimumVersion: "6.4" },
    Actions: [], ...has,
  }));
  return { id: `oa-${uuid.replaceAll(".", "-")}`, name, dir: to, unpacked: true };
}

/// The real menu, as its package has it.
function radial(dir) {
  const from = join(PLUGINS, "radial"), to = join(dir, "plugins/com.nervedeck.radial");
  mkdirSync(join(to, "bin"), { recursive: true });
  for (const part of ["manifest.json", "icons"]) cpSync(join(from, part), join(to, part), { recursive: true });
  symlinkSync(BIN.radial, join(to, "bin/radial-linux"));
  return { id: "oa-com-nervedeck-radial", name: "Radial Menu", dir: to, unpacked: true };
}

function run(name) {
  const dir = mkdtempSync(join(tmpdir(), "nd-e2e-"));
  const home = join(dir, "home");
  for (const d of ["home", "run", "xdg/config", "xdg/cache", "xdg/data"]) mkdirSync(join(dir, d), { recursive: true, mode: 0o700 });
  const write = (file, data) => {
    mkdirSync(dirname(join(home, file)), { recursive: true });
    writeFileSync(join(home, file), typeof data === "string" || Buffer.isBuffer(data) ? data : JSON.stringify(data));
  };
  const settings = (more = {}) => write("settings.json", { language: "en", start_minimized: true, terms_accepted: { version: "2026-12-19" }, onboarding_done: true, first_run_done: true, controlApi: { enabled: true }, ...more });
  settings();
  const { setup, menu = true, real, screens = 1, network } = scenarios[name];
  const plugins = real ? [radial(home)] : menu ? [plugin(home, "com.nervedeck.radial", "Fake Radial", { Devices: { HostLayouts: ["radial"], OnDemand: true } })] : [];
  setup?.({ dir, home, write, settings, plugins, plugin: (...a) => plugins.push(plugin(home, ...a)), phone: BIN.phone });
  write("plugin-registry.json", plugins);
  writeFileSync(join(dir, "mode"), "stay");
  writeFileSync(join(dir, "bus.conf"), BUS);

  const own = [HERE, dirname(BIN.app), dirname(BIN.phone), dir];
  const env = {
    E2E: dir, E2E_APP: BIN.app, E2E_PHONE: BIN.phone, E2E_POKE: BIN.poke, KWIN_WAYLAND_NO_PERMISSION_CHECKS: "1", KWIN_SCREENSHOT_NO_PERMISSION_CHECKS: "1", NERVEDECK_HOME: home, RUST_LOG: "info,zbus=warn,tracing=warn", XDG_RUNTIME_DIR: join(dir, "run"), KDE_FULL_SESSION: "",
    XDG_CONFIG_HOME: join(dir, "xdg/config"), XDG_CACHE_HOME: join(dir, "xdg/cache"), XDG_DATA_HOME: join(dir, "xdg/data"),
    ...scenarios[name].env,
  };
  const box = [
    "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/run", "--tmpfs", "/tmp",
    // KWin puts XWayland's socket there, but does not make the folder.
    "--perms", "1777", "--dir", "/tmp/.X11-unix",
    ...(existsSync("/dev/dri") ? ["--dev-bind", "/dev/dri", "/dev/dri"] : []),
    ...(existsSync(join(homedir(), ".config/NerveDeck")) ? ["--tmpfs", join(homedir(), ".config/NerveDeck")] : []),
    ...own.flatMap((d) => [d === dir ? "--bind" : "--ro-bind", d, d]),
    ...(network ? [] : ["--unshare-net"]), "--unshare-pid", "--die-with-parent",
    ...["DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"].flatMap((v) => ["--unsetenv", v]),
    ...Object.entries(env).flatMap(([k, v]) => ["--setenv", k, v]),
  ];
  writeFileSync(join(dir, "inside.sh"), `#!/bin/sh\nexec "${process.execPath}" "${join(HERE, "inside.mjs")}" ${name} > "${dir}/out" 2>&1\n`, { mode: 0o755 });
  const around = network ? ["bwrap", "--dev-bind", "/", "/", "--unshare-user", "--unshare-net", "--die-with-parent", "--cap-add", "CAP_NET_ADMIN", "sh", "-c", NETWORK, "sh"] : [];
  const kwin = ["kwin_wayland", "--virtual", "--no-lockscreen", "--no-global-shortcuts", "--width", "1300", "--height", "1000", "--socket", "nd-e2e", ...(real ? ["--xwayland", "--output-count", String(screens)] : []), "--exit-with-session", join(dir, "inside.sh")];
  const started = Date.now();
  const desktop = openSync(join(dir, "desktop.log"), "w");
  return new Promise((done) => {
    const child = spawn("timeout", ["-k", "3", String(LIMIT_S), ...around, "bwrap", ...box, "dbus-run-session", `--config-file=${join(dir, "bus.conf")}`, "--", ...kwin], { stdio: ["ignore", desktop, desktop] });
    child.on("exit", () => {
      if (keep && real) console.log(`       pictures: ${dir}/*.png`);
      const read = (f) => (existsSync(join(dir, f)) ? readFileSync(join(dir, f), "utf8") : "");
      const out = read("out").trim();
      const ok = out.endsWith("PASSED");
      console.log(`${ok ? "ok    " : "FAILED"} ${name} (${((Date.now() - started) / 1000).toFixed(1)} s)`);
      if (!ok) console.log(`${out || "it did not start"}\n--- the app's log\n${read("host.log").split("\n").slice(-25).join("\n")}`);
      if (keep) console.log(`       ${dir}`);
      else rmSync(dir, { recursive: true, force: true });
      done(ok);
    });
  });
}

const results = await Promise.all(names.map(run));
process.exit(results.every(Boolean) ? 0 : 1);
