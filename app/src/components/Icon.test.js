import { describe, expect, it } from "vitest";
import { monogramHue } from "./Icon";

describe("monogramHue", () => {
  it("is stable per name and stays in the green-aqua arc", () => {
    expect(monogramHue("Browser")).toBe(monogramHue("Browser"));
    for (const n of ["", "a", "Browser", "Photoshop", "日本", "zzzzzzzzzzzz"]) {
      const h = monogramHue(n);
      expect(h).toBeGreaterThanOrEqual(140);
      expect(h).toBeLessThanOrEqual(200);
    }
  });
});
