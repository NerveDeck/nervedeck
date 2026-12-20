import { describe, expect, it } from "vitest";
import { overlayOpenedAction, overlaySoleAction } from "./soleAction";
import { profileToRoot } from "@/overlay/runtime/tree";

const dial = { id: "s1", label: "Volume", icon: "volume-2", kind: { type: "dial", min: 0, max: 100, inputs: { step: 1 } } };
const key = { id: "b1", label: "Lock", kind: { type: "key" } };

describe("a profile that opens its only action", () => {
  it("qualifies on the overlay with one dial", () => {
    expect(overlaySoleAction({ items: [dial] })).toBe(dial);
    expect(overlaySoleAction({ items: [key] })).toBeNull();
    expect(overlaySoleAction({ items: [dial, key] })).toBeNull();
    expect(overlaySoleAction({ items: [] })).toBeNull();
  });

  it("opens only when the profile asks for it", () => {
    expect(overlayOpenedAction({ items: [dial] })).toBeNull();
    expect(overlayOpenedAction({ open_action: true, items: [dial] })).toBe(dial);
    expect(overlayOpenedAction({ open_action: true, items: [dial, key] })).toBeNull();
  });

  it("makes the dial the overlay's root", () => {
    const root = profileToRoot({ name: "P", open_action: true, items: [dial] });
    expect(root).toMatchObject({ type: "root", dial: true, name: "Volume", source: dial });
    expect(root.children).toEqual([]);
  });

  it("keeps the profile ring without the switch", () => {
    const root = profileToRoot({ name: "P", items: [dial] });
    expect(root.type).toBe("root");
    expect(root.children).toHaveLength(1);
    expect(root.children[0].dial).toBe(true);
  });
});
