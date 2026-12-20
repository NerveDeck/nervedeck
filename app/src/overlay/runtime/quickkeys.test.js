import { describe, expect, it } from "vitest";
import { isItemKey, keyLabel, normalizeVk, ringKeys, vkOf } from "./quickkeys";
import { toMenuItems } from "./tree";

const item = (id, key) => ({ id, label: id, kind: { type: "button" }, ...(key ? { key } : {}) });

describe("item keys", () => {
  it("numbers items 1–9 then 0, in ring order", () => {
    const ring = Array.from({ length: 11 }, (_, i) => item(`i${i}`));
    expect(ringKeys(ring).map(keyLabel)).toEqual(["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", ""]);
  });

  it("keeps an item's own key and skips the digits siblings already use", () => {
    const ring = [item("a"), item("b", "k:49"), item("c", "k:65"), item("d")];
    expect(ringKeys(ring).map(keyLabel)).toEqual(["2", "1", "A", "3"]);
  });

  it("numbers nothing with numbering off", () => {
    expect(ringKeys([item("a"), item("b", "k:112")], false).map(keyLabel)).toEqual(["", "F1"]);
  });

  it("treats the numpad as the digit row and rejects the overlay's own keys", () => {
    expect(normalizeVk(0x63)).toBe(0x33);
    expect(ringKeys([item("a", "k:99")])).toEqual([0x33]);
    expect(isItemKey(vkOf("k:13"))).toBe(false);
    expect(isItemKey(vkOf("k:17"))).toBe(false);
    expect(vkOf("m:middle")).toBeNull();
    expect(ringKeys([item("a", "k:27")], false)).toEqual([null]);
  });

  it("puts the keys on the menu nodes of every ring", () => {
    const nodes = toMenuItems([item("a"), { id: "f", label: "F", kind: { type: "folder", items: [item("x", "k:88"), item("y")] } }]);
    expect(nodes.map((n) => n.keyLabel)).toEqual(["1", "2"]);
    expect(nodes[1].children.map((n) => n.keyLabel)).toEqual(["X", "1"]);
  });
});
