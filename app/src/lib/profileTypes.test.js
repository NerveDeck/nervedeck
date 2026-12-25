import { beforeAll, describe, expect, it, vi } from "vitest";

// What the host's `get_profile_types` answers (nervedeck_core::profile_types).
const TYPES = [
  { id: "overlay", label: "Overlay", surface: "overlay", kinds: ["key", "dial", "multi", "folder", "link"] },
  { id: "grid", label: "Grid", surface: "deck", kinds: ["key", "multi", "folder", "link"] },
  { id: "radial", label: "Radial", surface: "deck", kinds: ["key", "dial", "multi", "folder", "link"], matrix: [Array(8).fill("key")], shape: "ring" },
  { id: "usb-deck:keys4x2-dials4", label: "4 x 2 keys, 4 dials", surface: "deck", kinds: ["key", "folder", "dial_slot"], plugin: "usb-deck",
    matrix: [["key", "key", "key", "key"], ["key", "key", "key", "key"], ["strip", "strip", "strip", "strip"], ["dial", "dial", "dial", "dial"]] },
];
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => TYPES) }));

const { gridOf, loadProfileTypes, controlAt, neighbourIn, supportsKind, supportsKindAt, typeIdOf, typeInfo } = await import("./profileTypes");

describe("supportsKind", () => {
  it("allows everything until the types have loaded (the host still refuses what it can't run)", () => {
    expect(supportsKind("overlay", "slider")).toBe(true);
  });

  describe("once loaded", () => {
    beforeAll(() => loadProfileTypes());

    it("has keys, dials and the layouts on the overlay, and no old kinds", () => {
      for (const k of ["key", "dial", "multi", "folder", "link"]) expect(supportsKind("overlay", k)).toBe(true);
      for (const k of ["button", "toggle", "hold", "slider", "dynamic"]) expect(supportsKind("overlay", k)).toBe(false);
    });

    it("has keys but no dial on the grid (a phone has only keys)", () => {
      expect(supportsKind("grid", "key")).toBe(true);
      expect(supportsKind("grid", "dial")).toBe(false);
    });

    it("lets the filler cells sit anywhere and treats an unknown type as the grid", () => {
      for (const k of ["empty", "back"]) expect(supportsKind("grid", k)).toBe(true);
      expect(supportsKind("from-a-gone-plugin", "key")).toBe(true);
      expect(supportsKind("from-a-gone-plugin", "dial")).toBe(false);
    });

    it("reads a profile's type, grid when it has none, and its fixed grid", () => {
      expect(typeIdOf({})).toBe("grid");
      expect(typeIdOf({ type: "overlay" })).toBe("overlay");
    });
  });
});

describe("a device layout", () => {
  const T = "usb-deck:keys4x2-dials4";
  let matrix;
  beforeAll(async () => { await loadProfileTypes(); matrix = typeInfo(T).matrix; });

  it("is no grid", () => {
    expect(gridOf(T)).toBeNull();
    expect(gridOf("grid")).toBeNull();
  });

  it("holds its keys in reading order, then its dials", () => {
    expect([0, 7, 8, 11, 12, -1].map((i) => controlAt(matrix, i))).toEqual(["key", "key", "dial", "dial", null, null]);
  });

  it("moves between controls by where they are", () => {
    expect(neighbourIn(matrix, 5, "up")).toBe(1);
    expect(neighbourIn(matrix, 5, "down")).toBe(9);
    expect(neighbourIn(matrix, 1, "up")).toBe(-1);
    expect(neighbourIn(matrix, 11, "right")).toBe(-1);
  });

  it("lets a ring's key take a dial, which a device's key does not", () => {
    expect(supportsKindAt("radial", 7, "dial")).toBe(true);
    expect(supportsKindAt("radial", 8, "key")).toBe(false);
    expect(supportsKindAt("radial", 0, "dial_slot")).toBe(false);
    expect(supportsKindAt(T, 0, "dial")).toBe(false);
  });

  it("takes each control's own kinds", () => {
    expect(supportsKindAt(T, 0, "key")).toBe(true);
    expect(supportsKindAt(T, 0, "dial_slot")).toBe(false);
    expect(supportsKindAt(T, 9, "dial_slot")).toBe(true);
    expect(supportsKindAt(T, 9, "key")).toBe(false);
    expect(supportsKindAt(T, 12, "key")).toBe(false);
    expect(supportsKindAt(T, 12, "empty")).toBe(true);
    expect(supportsKindAt(T, 0, "slider")).toBe(false);
    expect(supportsKindAt("grid", 40, "key")).toBe(true);
  });
});
