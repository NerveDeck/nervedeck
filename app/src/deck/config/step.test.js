import { describe, expect, it } from "vitest";
import { DECK_COLS, DECK_SIZE } from "@/lib/deck";
import { cellAhead } from "./step";
import { emptyGrid } from "./model";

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
