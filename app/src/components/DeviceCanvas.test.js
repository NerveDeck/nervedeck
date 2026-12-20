import { describe, expect, it } from "vitest";
import { deviceLayout } from "./DeviceCanvas";

const rows = (n, c) => Array(n).fill(c);

describe("deviceLayout", () => {
  it("draws the key rows, the strip across the keys and a dial under each section", () => {
    const lay = deviceLayout([rows(4, "key"), rows(4, "key"), rows(4, "strip"), rows(4, "dial")], { w: 800, h: 100 });
    expect(lay.w).toBe(214);
    expect(lay.keys[5]).toMatchObject({ i: 5, x: 56, y: 56 });
    expect(lay.strips).toEqual([{ x: 0, y: 112, w: 214, h: 26.75 }]);
    expect(lay.sections.map((s) => s.x)).toEqual([0, 53.5, 107, 160.5]);
    expect(lay.knobs[0]).toMatchObject({ i: 0, x: 3.75, w: 46 });
    expect(lay.h).toBe(lay.knobs[0].y + 46);
  });

  it("centres short rows, leaves holes and needs no dials", () => {
    const lay = deviceLayout([rows(4, "key"), ["key", "", "key"]]);
    expect(lay.keys).toHaveLength(6);
    expect(lay.keys[4]).toMatchObject({ x: 28, y: 56 });
    expect(lay.keys[5]).toMatchObject({ x: 140, y: 56 });
    expect(lay.strips).toEqual([]);
    expect(lay.h).toBe(102);
  });

  it("is as wide as its widest row", () => {
    expect(deviceLayout([rows(9, "key"), rows(6, "dial")]).w).toBe(9 * 56 - 10);
  });
});
