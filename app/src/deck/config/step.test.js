import { beforeAll, describe, expect, it, vi } from "vitest";
import { DECK_COLS, DECK_SIZE } from "@/lib/deck";
import { emptyGrid } from "./model";

const PLUS = { id: "usb-deck:plus", surface: "deck", kinds: ["key", "dial_slot"],
  matrix: [["key", "key", "key", "key"], ["key", "key", "key", "key"], ["strip", "strip", "strip", "strip"], ["dial", "dial", "dial", "dial"]] };
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => [PLUS]) }));

const { loadProfileTypes } = await import("@/lib/profileTypes");
const { cellAhead } = await import("./step");

const profile = (slices) => ({ id: "p", name: "P", slices });

describe("arrow keys on the deck", () => {
  const grid = emptyGrid();
  const go = (at, dir, cells = grid) => cellAhead(profile(cells), [], cells, at, dir);

  it("starts at the first key", () => expect(go(-1, "right")).toBe(0));
  it("goes to empty keys too, in all four directions", () => {
    const at = DECK_COLS + 1;
    expect([go(at, "left"), go(at, "right"), go(at, "up"), go(at, "down")]).toEqual([at - 1, at + 1, 1, at + DECK_COLS]);
  });
  it("stops at the edges and doesn't wrap", () => {
    expect([go(0, "left"), go(0, "up"), go(DECK_COLS - 1, "right"), go(DECK_SIZE - 1, "down")]).toEqual([-1, -1, -1, -1]);
  });
  it("passes over a folder's Back key", () => {
    const cells = grid.map((c, i) => (i === 1 ? { ...c, kind: { type: "back" } } : c));
    expect(go(0, "right", cells)).toBe(2);
    expect(go(2, "left", cells)).toBe(0);
  });
});

describe("arrow keys on a device's own layout", () => {
  beforeAll(() => loadProfileTypes());
  const items = Array.from({ length: 12 }, (_, i) => ({ id: String(i), kind: { type: i < 8 ? "empty" : "dial_slot" } }));
  const go = (at, dir) => cellAhead({ ...profile(items), type: PLUS.id }, [], items, at, dir);

  it("goes from the keys down to the dial under them, over the screen strip, and back", () => {
    expect([go(-1, "right"), go(1, "down"), go(5, "down"), go(9, "up")]).toEqual([0, 5, 9, 5]);
  });
  it("runs on from the last key to the first dial, and stops at the ends", () => {
    expect([go(7, "right"), go(8, "left"), go(0, "left"), go(11, "right"), go(10, "down")]).toEqual([8, 7, -1, -1, -1]);
  });
});
