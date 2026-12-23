import { describe, expect, it } from "vitest";
import { renderToString } from "react-dom/server";
import { ConfigStoreProvider } from "./store";
import { NavSwitch, TopBar } from "./TopBar";
import { SettingsView } from "./SettingsView";

const noop = () => {};
const render = (node) => renderToString(<ConfigStoreProvider value={{ startTour: noop }}>{node}</ConfigStoreProvider>);

describe("config window shell", () => {
  it("top bar and settings render", () => {
    // The surface switch is its own control (centred in the window); the bar holds the actions.
    expect(render(<NavSwitch value="overlays" onChange={noop} />)).toContain("Deck");
    expect(render(<TopBar view="overlays" onToggleSettings={noop} saveStatus="saved" notifications={[]} />)).toContain('aria-label="Settings"');
    const settings = render(<SettingsView />);
    expect(settings).toContain("General");
    expect(settings).not.toContain("Default Profile");
    expect(settings).not.toContain("Appearance");
  });
});
