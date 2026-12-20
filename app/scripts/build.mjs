// Windows ships only as MSIX (scripts/package-msix.ps1 builds the exe itself);
// every other OS uses the normal Tauri bundler (dmg on macOS; deb and rpm on Linux).
// On a Linux host with makepkg (Arch and its derivatives), the pacman package is built
// from the deb afterwards (scripts/package-arch.mjs).
import { spawnSync } from "node:child_process";
const args = process.argv.slice(2);
const [cmd, cmdArgs] = process.platform === "win32"
  ? ["powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "../scripts/package-msix.ps1"]]
  : ["npx", ["tauri", "build", ...args]];
let status = spawnSync(cmd, cmdArgs, { stdio: "inherit", shell: process.platform !== "win32" }).status ?? 1;

// Only for the plain build: extra Tauri arguments (--debug, --bundles, --target) change what
// gets built and where, so run `npm run build:arch` yourself after those.
if (status === 0 && process.platform === "linux" && !args.length
    && spawnSync("makepkg", ["--version"], { stdio: "ignore" }).status === 0) {
  status = spawnSync("node", ["../scripts/package-arch.mjs"], { stdio: "inherit" }).status ?? 1;
}
process.exit(status);
