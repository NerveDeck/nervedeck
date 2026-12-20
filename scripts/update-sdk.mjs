// Moves nervedeck-os (our own crate, from nervedeck-sdk's master) to its latest commit before a
// build, so the app never waits on a manual `cargo update`. Cargo.lock still records the commit
// each build used. Offline, a local build keeps the locked commit with a warning; on CI
// (`CI` set) a failed update fails the build, so a release never ships a stale SDK silently.
import { spawnSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const status = spawnSync("cargo", ["update", "-p", "nervedeck-os"], { cwd: root, stdio: "inherit" }).status;
if (status !== 0) {
  if (process.env.CI) process.exit(status ?? 1);
  console.warn("warning: couldn't update nervedeck-os (offline?); building with the locked commit");
}
