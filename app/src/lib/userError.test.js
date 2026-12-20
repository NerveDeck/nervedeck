import { describe, expect, it, vi } from "vitest";
import { isCancelled, userError, withError } from "./userError";
import { strings } from "./i18n";

vi.spyOn(console, "warn").mockImplementation(() => {});
const e = strings.errors;

describe("userError", () => {
  it("maps known causes", () => {
    expect(userError("error sending request for url (https://x/plugins/index.json)")).toBe(e.network);
    expect(userError("Permission denied (os error 13)")).toBe(e.permission);
    expect(userError("No such file or directory (os error 2)")).toBe(e.file_missing);
    expect(userError("expected value at line 1 column 1")).toBe(e.bad_file);
    expect(userError(new Error("HTTP 503 Service Unavailable"))).toBe(e.server);
  });

  it("hides technical text", () => {
    expect(userError("called `Option::unwrap()` on a `None` value")).toBe(e.generic);
    expect(userError(new TypeError("Cannot read properties of undefined (reading 'id')"))).toBe(e.generic);
    expect(userError("")).toBe(e.generic);
  });

  it("keeps plain host sentences", () => {
    expect(userError("plugin not found")).toBe("Plugin not found.");
    expect(userError("That name is taken.")).toBe("That name is taken.");
  });

  it("fills templates and spots cancels", () => {
    expect(withError("Couldn't save. {err}", "os error 28")).toBe(`Couldn't save. ${e.disk_full}`);
    expect(isCancelled("cancelled")).toBe(true);
    expect(isCancelled("boom")).toBe(false);
  });
});
