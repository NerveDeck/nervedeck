import { describe, expect, it } from "vitest";
import { typeBadge, typeBadgeBody } from "./typeBadge";

describe("typeBadge", () => {
  it("marks only the layouts that don't read as a plain key", () => {
    for (const t of ["key", "dial", "multi", "empty", "back", undefined]) expect(typeBadge(t)).toBeNull();
    for (const t of ["folder", "link"]) {
      expect(typeBadge(t)).toBe(t);
      expect(typeBadgeBody(t)).not.toBe("");
    }
  });
});
