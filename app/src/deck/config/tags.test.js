import { describe, expect, it } from "vitest";
import { allTags, cleanTag, hasTag, profileType } from "./tags";

describe("deck tags", () => {
  it("lists each tag once, sorted, matching case-insensitively", () => {
    const profiles = [{ tags: ["Work", "stream"] }, { tags: ["work", "Alpha"] }, {}];
    expect(allTags(profiles)).toEqual(["Alpha", "stream", "Work"]);
    expect(hasTag({ tags: ["Work"] }, "work")).toBe(true);
    expect(hasTag({}, "work")).toBe(false);
  });
  it("cleans typed tags", () => {
    expect(cleanTag("  live   stream ")).toBe("live stream");
    expect(cleanTag("x".repeat(60))).toHaveLength(32);
  });
  it("treats a profile without a type as a grid", () => {
    expect(profileType({})).toBe("grid");
    expect(profileType({ type: "overlays" })).toBe("overlays");
  });
});
