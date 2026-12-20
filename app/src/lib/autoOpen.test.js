import { describe, expect, it } from "vitest";
import { choiceOf, isRegex, newCondition, normalizeRule, ruleSummary, screenPreset, storeRule } from "./autoOpen";

describe("auto-open rules", () => {
  it("reads the older single-field rule as one condition", () => {
    expect(normalizeRule({ match: "Code.exe", match_mode: "process" }))
      .toEqual({ combine: "all", conditions: [{ kind: "app", value: "Code.exe" }] });
    expect(normalizeRule({ match: "YouTube", match_mode: "title" }).conditions[0].kind).toBe("title");
    expect(normalizeRule({ match: "  " }).conditions).toEqual([]);
    expect(normalizeRule(null)).toEqual({ combine: "all", conditions: [] });
  });

  it("keeps conditions being typed and clears the rule when none are left", () => {
    expect(storeRule({ combine: "any", conditions: [{ kind: "title", value: "" }] }))
      .toEqual({ combine: "any", conditions: [{ kind: "title", value: "" }] });
    expect(storeRule({ combine: "all", conditions: [] })).toBeNull();
    expect(normalizeRule({ conditions: [{ kind: "bogus" }, { kind: "app", value: "x" }] }).conditions).toHaveLength(1);
  });

  it("names screen presets and falls back to custom", () => {
    expect(screenPreset(newCondition("screen"))).toBe("left");
    expect(screenPreset({ x0: 0.5, y0: 0.5, x1: 1, y1: 1 })).toBe("bottom_right");
    expect(screenPreset({ x0: 0.1, y0: 0, x1: 0.4, y1: 1 })).toBe("custom");
  });

  it("recognises /regex/flags like the matcher", () => {
    expect(isRegex("/code|cursor/i")).toBe(true);
    expect(isRegex("/home")).toBe(false);
    expect(isRegex("/a/q")).toBe(false);
    expect(isRegex("code")).toBe(false);
  });

  it("summarises for the profile list", () => {
    expect(ruleSummary({ match: "code.exe" }, "Area")).toBe("code.exe");
    expect(ruleSummary({ conditions: [{ kind: "screen", ...newCondition("screen") }, { kind: "app", value: "figma", not: true }] }, "Area"))
      .toBe("≠ figma +1");
    expect(ruleSummary({ conditions: [{ kind: "screen", x0: 0, y0: 0, x1: 1, y1: 1 }] }, "Area")).toBe("Area");
    expect(ruleSummary({ conditions: [{ kind: "app", value: "" }] }, "Area")).toBeNull();
  });
});

it("keeps signal conditions, and drops what is gone", () => {
  const r = normalizeRule({ conditions: [{ kind: "selection", value: "/^https?:/" }, { kind: "signal", signal: "files.extension", value: ["png"] }, { kind: "files", value: "image" }, { kind: "nope", value: "x" }] });
  expect(r.conditions.map((c) => c.kind)).toEqual(["signal"]);
});

it("names a condition's picker choice and summarises a set", () => {
  expect(choiceOf({ kind: "app", value: "x" })).toBe("app");
  expect(choiceOf({ kind: "signal", signal: "files.extension", not: true })).toBe("signal:files.extension!");
  expect(newCondition("signal", "files.extension")).toEqual({ kind: "signal", signal: "files.extension", value: "" });
  expect(ruleSummary({ conditions: [{ kind: "signal", signal: "files.extension", value: ["png", "pdf"] }] }, "Area")).toBe("png, pdf");
  expect(ruleSummary({ conditions: [{ kind: "signal", signal: "files.extension", value: [] }] }, "Area")).toBeNull();
});
