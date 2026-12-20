import { describe, expect, it } from "vitest";
import { glyphFontSize, glyphText } from "./glyph";

describe("glyph", () => {
  it("falls back to the name's first letter, else short icon text", () => {
    expect(glyphText({ name: "workflow" }, null)).toBe("W");
    expect(glyphText({ name: "  " }, null)).toBe("?");
    expect(glyphText({ name: "Music" }, "🎵")).toBe("🎵");
    expect(glyphText({ name: "Vol", iconText: "100" }, null)).toBe("100");
  });
  it("shrinks longer text so it fits the box", () => {
    expect(glyphFontSize("W")).toBeGreaterThan(glyphFontSize("75"));
    expect(glyphFontSize("75")).toBeGreaterThan(glyphFontSize("100"));
    expect(glyphFontSize("100") * 3 * 0.6).toBeLessThanOrEqual(100);
  });
});
