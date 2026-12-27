// The scenarios of run.mjs with the settings, in the window GPUI draws.
import assert from "node:assert/strict";
import { profiles } from "./canvas.mjs";

const AWAY = "move 120 850", SETTINGS = "key ctrl+51", PROFILES = "key ctrl+2", PLUGINS = "key ctrl+4";
const any = () => true, red = (colours) => colours["238,17,17"] > 100;
const GENERAL = "120 183", PERMISSIONS = "120 219", AUTOMATION = "120 255", UPDATES = "120 291", LOG = "120 327", ABOUT = "120 363";
const LIGHT = "1015 261", DARK = "1070 261", PRIVATE = "1082 554", LICENSE = "1074 615", ESC = "key 1", CLOSE = "1251 137";
/// Nearly all of it is light, or dark.
const share = (colours, is) => Object.entries(colours).reduce((sum, [colour, n]) => sum + (colour.split(",").every((part) => is(Number(part))) ? n : 0), 0) / Object.values(colours).reduce((a, b) => a + b);
const light = (colours) => share(colours, (part) => part > 225) > 0.6, dark = (colours) => share(colours, (part) => part < 60) > 0.6;

export const settings = {
  env: { NERVEDECK_WINDOW: "gpui" },
  mouse: true,
  setup: ({ settings, ...rest }) => {
    settings({ appearance: "dark" });
    profiles(rest);
  },
  async steps(t) {
    const saved = (what, test) => t.until(what, () => test(t.json("settings.json")));
    t.open();
    t.poke(AWAY);
    await t.shows("first", red);
    t.poke(`${SETTINGS} wait 400`);
    await t.shows("general", dark);
    // A sandbox has no keyboards.
    t.poke(`click ${PERMISSIONS} ${AWAY} wait 300`);
    await t.shows("permissions", dark);
    // A test build doesn't look for updates.
    t.poke(`click ${UPDATES} ${AWAY} wait 300`);
    await t.shows("updates", dark);
    t.poke(`click ${AUTOMATION} ${AWAY} wait 300`);
    await t.shows("automation", dark);
    t.poke(`click ${LOG} ${AWAY} wait 300`);
    await t.shows("log", dark);
    t.poke(`click ${ABOUT} ${AWAY} wait 300`);
    await t.shows("about", dark);
    t.poke(`click ${LICENSE} ${AWAY} wait 300`);
    await t.shows("license", dark);
    t.poke(`${ESC} wait 200`);
    t.poke(`click ${GENERAL} wait 200`);

    // The other pages follow at once, with the icons on their tiles.
    t.poke(`click ${LIGHT} ${AWAY} wait 300`);
    await saved("light is saved", (all) => all.appearance === "light");
    await t.shows("light", light);
    t.poke(`${PROFILES} wait 600`);
    await t.shows("light_profiles", (colours) => light(colours) && red(colours));
    t.poke(`${PLUGINS} wait 600`);
    await t.shows("light_plugins", light);
    t.poke(`${SETTINGS} wait 200 click ${DARK} ${PROFILES} ${AWAY} wait 600`);
    await t.shows("dark_profiles", (colours) => dark(colours) && red(colours));

    // It is so again the next time.
    t.poke(`${SETTINGS} wait 200 click ${LIGHT} click ${PRIVATE}`);
    await saved("both are saved", (all) => all.appearance === "light" && all.private_context === true && all.controlApi.enabled === true);
    t.poke(`click ${CLOSE}`);
    await t.until("the window is closed", () => t.windows().length === 0);
    t.open();
    t.poke(AWAY);
    await t.shows("second", (colours) => light(colours) && red(colours));
    t.poke(`${SETTINGS} wait 300`);
    await t.shows("light_general", light);
    for (const [name, at] of Object.entries({ permissions: PERMISSIONS, automation: AUTOMATION, log: LOG, about: ABOUT })) {
      t.poke(`click ${at} ${AWAY} wait 300`);
      await t.shows(`light_${name}`, light);
    }
  },
};
