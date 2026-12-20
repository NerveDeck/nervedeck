import { describe, expect, it } from "vitest";
import { getActionsByPlugin, getPluginInfo, initPlugins } from "./index.js";
import { missingCompanions } from "./companions.js";

const plugin = (id, extra = {}) => ({
  manifest: { id, name: id, ...extra },
  actions: { actions: [{ id: `${id}-press-00000000`, label: "Press", type: "button" }] },
  companions: extra._companions ?? [],
});

describe("plugins that need setup or a companion", () => {
  it("keeps setup-required plugins in the pickers, marked", () => {
    initPlugins({ plugins: [plugin("discord", { setup_required: true }), plugin("obs")] });
    const groups = Object.fromEntries(getActionsByPlugin("button").map((g) => [g.pluginId, g.setupRequired]));
    expect(groups).toMatchObject({ discord: true, obs: false });
  });

  it("names the declared companions that are known to be missing", () => {
    const browser = { id: "browser", name: "NerveDeck Browser Companion", stores: [] };
    initPlugins({ plugins: [plugin("browser-plugin", { _companions: [browser] })] });
    const info = getPluginInfo("browser-plugin");
    expect(info.companions).toEqual([browser]);
    expect(missingCompanions({}, "browser-plugin", info.companions)).toEqual([]);
    expect(missingCompanions({ "browser-plugin": [{ id: "browser", status: "waiting" }] }, "browser-plugin", info.companions)).toEqual([]);
    expect(missingCompanions({ "browser-plugin": [{ id: "browser", status: "missing" }] }, "browser-plugin", info.companions)).toEqual([browser]);
  });
});
