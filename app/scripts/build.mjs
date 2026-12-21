// The normal Tauri bundler on every OS: an NSIS installer on Windows (per-user, unsigned), a
// universal .app on macOS (release.yml packs it), deb and rpm on Linux (targets in tauri.<os>.conf.json).
// On a Linux host with makepkg (Arch and its derivatives), the pacman package is built
// from the deb afterwards (scripts/package-arch.mjs).
import { spawnSync } from "node:child_process";
const args = process.argv.slice(2);
let status = spawnSync("npx", ["tauri", "build", ...args], { stdio: "inherit", shell: true }).status ?? 1;

// Only for the plain build: extra Tauri arguments (--debug, --bundles, --target) change what
// gets built and where, so run `npm run build:arch` yourself after those.
if (status === 0 && process.platform === "linux" && !args.length
    && spawnSync("makepkg", ["--version"], { stdio: "ignore" }).status === 0) {
  status = spawnSync("node", ["../scripts/package-arch.mjs"], { stdio: "inherit" }).status ?? 1;
}
process.exit(status);
