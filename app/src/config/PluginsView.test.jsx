import { describe, expect, it } from "vitest";
import { renderToString } from "react-dom/server";
import { ConfigStoreProvider } from "./store";
import { PluginDetailPage, PluginInspector, PluginListPage, toAvailableView, toInstalledView } from "./PluginsView";

const noop = () => {};
const render = (node) => renderToString(<ConfigStoreProvider value={{ startTour: noop }}>{node}</ConfigStoreProvider>);

// What the page builds for an installed Stream Deck plugin: registry entry, manifest meta, its catalog actions.
const entry = { id: "oa-com-example-counter", name: "Counter", dir: "/x", unpacked: true };
const meta = { pluginId: entry.id, pluginName: "Counter", pluginIcon: null, version: "1.2.0", author: "Example", description: "Counts.", platforms: null, uses: [], companions: [] };
const actions = [{ id: "counter-key", label: "Count", icon: null, type: "button", needs: [], pi: true, disabled: null }];
const plugin = toInstalledView(entry, meta, actions, "running");

const published = { id: "oa-com-nervedeck-weather", uuid: "com.nervedeck.weather", name: "Weather", version: "2.0.0", author: "NerveDeck", tags: [], platforms: ["linux", "macos", "windows"], firstParty: true };
const available = toAvailableView(published);

describe("plugins page", () => {
  it("offers an update only when the registry's version is newer, never for an unpacked folder", () => {
    const at = (version, unpacked = false) => toInstalledView({ ...entry, unpacked }, meta, actions, "running", { ...published, version }).updateAvailable;
    expect(at("1.3.0")).toBe(true);
    expect(at("1.2.0")).toBe(false);
    expect(at("1.3.0", true)).toBe(false);
  });

  it("renders the list, an installed plugin's page and its panel without a setup field", () => {
    const list = render(
      <PluginListPage busy={false} pending={null} search="" setSearch={noop} setupRequiredPlugins={[]} installedPlugins={[plugin]} availablePlugins={[available]} registry={{ status: "ready", plugins: [], error: null }} onRetryRegistry={noop}
        community={{ status: "idle", items: [], error: null }} onLoadCommunity={noop} focusId={plugin.id} onFocus={noop} onOpen={noop}
        onInstall={noop} onLoadUnpacked={noop} onInstallFromRegistry={noop} installingId={null} onSetup={noop} />,
    );
    expect(list).toContain("Weather");
    const detail = render(
      <PluginDetailPage plugin={plugin} busy={false} pending={null} installing={false} logText="" loadingLog={false} readmeText="" loadingReadme={false}
        activeTab="details" setActiveTab={noop} onBack={noop} onSetup={noop} onInstallFromRegistry={noop} onStart={noop} onStop={noop} onRemove={noop} onRefreshLog={noop} />,
    );
    expect(detail).toContain("Counter");
    const panel = render(<PluginInspector plugin={plugin} busy={false} pending={null} installing={false} onInstallFromRegistry={noop} onStart={noop} onStop={noop} onSetup={noop} onOpen={noop} onRemove={noop} />);
    expect(panel).toContain("Counter");
  });

  it("renders a plugin with no actions and no settings page (a headless plugin)", () => {
    const headless = toInstalledView({ id: "oa-dev", name: "Device", unpacked: false }, { ...meta, pluginId: "oa-dev" }, [], undefined);
    expect(render(<PluginInspector plugin={headless} busy={false} pending={null} installing={false} onInstallFromRegistry={noop} onStart={noop} onStop={noop} onSetup={noop} onOpen={noop} onRemove={noop} />)).toContain("Device");
  });
});
