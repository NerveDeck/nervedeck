import { describe, expect, it } from "vitest";
import * as math from "./math";
import { dialScale } from "./dialface";

describe("overlay layout (Kando port)", () => {
  it("spreads unlocked items evenly from the top", () => {
    expect(math.computeItemAngles([{}, {}, {}, {}])).toEqual([0, 90, 180, 270]);
  });

  it("keeps a locked angle and fills the gaps around it", () => {
    const angles = math.computeItemAngles([{}, { angle: 90 }, {}, {}]);
    expect(angles[1]).toBe(90);
    expect(new Set(angles).size).toBe(4);
  });

  it("leaves room for the parent link", () => {
    const angles = math.computeItemAngles([{}, {}, {}], 180);
    expect(angles).toEqual([0, 90, 270]);
    const { parentWedge } = math.computeItemWedges(angles, 180);
    expect(parentWedge.start).toBeLessThan(180);
    expect(parentWedge.end).toBeGreaterThan(180);
  });

  it("normalizes locked angles", () => {
    const items = [{ angle: 400 }, { angle: 30 }, {}];
    math.fixFixedAngles(items);
    expect(items[0].angle).toBe(40);
    expect(items[1].angle).toBe(390);
  });

  it("gives every one of 30 items its own wedge", () => {
    const angles = math.computeItemAngles(Array.from({ length: 30 }, () => ({})));
    const { itemWedges } = math.computeItemWedges(angles);
    expect(itemWedges).toHaveLength(30);
    for (let probe = 0.5; probe < 360; probe += 6) {
      expect(itemWedges.filter((w) => math.isAngleBetween(probe, w.start, w.end))).toHaveLength(1);
    }
  });
});

describe("dial scale", () => {
  const values = (kind) => dialScale(kind).map((s) => s.value);
  const majors = (kind) => dialScale(kind).filter((s) => s.major).map((s) => s.value);

  it("uses every step when they fit", () => {
    expect(values({ min: 0, max: 10, step: 1 })).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    expect(values({ min: 0, max: 1, step: 0.1 })).toEqual([0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1]);
  });

  it("thins a fine grid to a round multiple of the step", () => {
    const v = values({ min: 0, max: 100, step: 1 });
    expect(v).toHaveLength(51);
    expect(v.slice(0, 3)).toEqual([0, 2, 4]);
    expect(v.at(-1)).toBe(100);
    expect(values({ min: 0, max: 1000, step: 1 }).length).toBeLessThanOrEqual(51);
  });

  it("numbers round values and both ends", () => {
    expect(majors({ min: 0, max: 100, step: 1 })).toEqual([0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100]);
    expect(majors({ min: 0, max: 100, step: 5 })).toEqual([0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100]);
    // 255 is off the 50s grid: it is numbered, and 250 next to it is not.
    expect(majors({ min: 0, max: 255, step: 1 })).toEqual([0, 50, 100, 150, 200, 255]);
  });

  it("survives an empty range", () => {
    expect(dialScale({ min: 5, max: 5, step: 1 })).toEqual([{ value: 5, major: true }]);
  });
});

describe("dial scale angles", () => {
  it("sweep 300 degrees around the back link", () => {
    expect(math.computeDialAngles(3, 180)).toEqual([210, 0, 150]);
    const angles = math.computeDialAngles(51, 180);
    const { itemWedges, parentWedge } = math.computeItemWedges(angles, 180);
    expect(itemWedges).toHaveLength(51);
    expect(parentWedge.start).toBeLessThan(180);
    expect(parentWedge.end).toBeGreaterThan(180);
  });
});
