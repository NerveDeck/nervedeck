// Builds the pacman package (.pkg.tar.zst) from the .deb that `tauri build` just made, using
// packaging/arch/PKGBUILD with the local deb in place of the download.
//
//   node scripts/package-arch.mjs      -> target/release/bundle/arch/nervedeck-bin-<v>-1-x86_64.pkg.tar.zst
//
// `npm run build` (app/scripts/build.mjs) runs this on Linux hosts that have makepkg. The release
// workflow builds the same PKGBUILD in an Arch container instead (its build host is Ubuntu).
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const fail = (msg) => { console.error(`package-arch: ${msg}`); process.exit(1); };

const { version } = JSON.parse(readFileSync(join(root, "app/src-tauri/tauri.conf.json"), "utf8"));
const bundle = join(process.env.CARGO_TARGET_DIR || join(root, "target"), "release/bundle");
const debName = `NerveDeck_${version}_amd64.deb`;
const deb = join(bundle, "deb", debName);
if (!existsSync(deb)) fail(`${deb} not found; run the Tauri build with the deb target first`);
if (spawnSync("makepkg", ["--version"], { stdio: "ignore" }).status !== 0) fail("makepkg not found (pacman-based distros only)");

const out = join(bundle, "arch");
const work = join(out, "build");
rmSync(out, { recursive: true, force: true });
mkdirSync(work, { recursive: true });

// The deb sits next to the PKGBUILD, so makepkg uses it instead of downloading the released one.
const sha = createHash("sha256").update(readFileSync(deb)).digest("hex");
const pkgbuild = readFileSync(join(root, "packaging/arch/PKGBUILD"), "utf8")
  .replace(/^pkgver=.*$/m, `pkgver=${version}`)
  .replace(/^sha256sums=.*$/m, `sha256sums=('${sha}')`);
writeFileSync(join(work, "PKGBUILD"), pkgbuild);
copyFileSync(join(root, "packaging/arch/nervedeck.install"), join(work, "nervedeck.install"));
copyFileSync(deb, join(work, debName));

// --nodeps: the package only repacks files, so the run-time depends needn't be installed here.
// PKGDEST/PKGEXT/SRCDEST/BUILDDIR override whatever the user's makepkg.conf sets.
const { status } = spawnSync("makepkg", ["--nodeps", "--force"], {
  cwd: work,
  stdio: "inherit",
  env: { ...process.env, PKGDEST: out, PKGEXT: ".pkg.tar.zst", SRCDEST: work, BUILDDIR: work },
});
if (status !== 0) fail(`makepkg exited with ${status ?? "a signal"}`);
rmSync(work, { recursive: true, force: true });
