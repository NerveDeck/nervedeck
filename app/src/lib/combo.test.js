import { describe, expect, it } from "vitest";
import { comboKeys, comboOf } from "./combo";

const key = (k, mods = {}) => ({ key: k, code: "", ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods });

describe("recorded combos", () => {
  it("waits for a key that is no modifier", () => {
    for (const k of ["Control", "Alt", "Shift", "Meta"]) expect(comboOf(key(k, { ctrlKey: true }), false)).toBeNull();
    expect(comboOf(key("S", { ctrlKey: true, shiftKey: true }), false)).toBe("ctrl shift s");
  });
  it("records Tab, Esc, the space bar and arrows by name", () => {
    expect(["Tab", "Escape", " ", "ArrowLeft", "Delete", "F5"].map((k) => comboOf(key(k), false))).toEqual(["tab", "esc", "space", "left", "del", "f5"]);
  });
  it("on a Mac names Command and reads the key under an Option symbol", () => {
    expect(comboOf(key("ç", { altKey: true, code: "KeyC" }), true)).toBe("alt c");
    expect(comboOf(key("k", { metaKey: true, code: "KeyK" }), true)).toBe("cmd k");
    expect(comboOf(key("k", { metaKey: true, code: "KeyK" }), false)).toBe("win k");
  });
  it("shows them as keycaps", () => {
    expect(comboKeys("ctrl shift s", false)).toEqual(["Ctrl", "Shift", "S"]);
    expect(comboKeys("cmd space", true)).toEqual(["⌘", "Space"]);
    expect(comboKeys("", false)).toEqual([]);
    expect(comboKeys(null, false)).toEqual([]);
  });
});
