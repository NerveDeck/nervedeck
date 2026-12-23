import { describe, expect, it } from "vitest";
import { renderToString } from "react-dom/server";
import { SignalCondition } from "./AutoOpenRules";

const noop = () => {};

describe("a signal condition", () => {
  // Every kind a plugin can declare has a control.
  it.each([
    ["text", "report.txt"],
    ["number", 3],
    ["bool", true],
    ["enum", ["video"]],
  ])("renders for a %s signal", (kind, value) => {
    const decl = { id: "demo.signal", label: "Demo", kind, options: kind === "enum" ? [{ value: "video", label: "Video" }] : undefined };
    const html = renderToString(<SignalCondition cond={{ kind: "signal", signal: decl.id, value }} decl={decl} onChange={noop} onDetect={noop} />);
    expect(html).toContain("Value");
  });
});
