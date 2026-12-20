import { expect, it } from "vitest";
import { createHistory } from "./history";

it("undoes and redoes, clearing redo on a new edit", () => {
  const h = createHistory();
  ["a", "b", "c"].forEach(s => h.record(s));
  expect(h.undo()).toBe("b");
  expect(h.undo()).toBe("a");
  expect(h.undo()).toBeNull();
  expect(h.redo()).toBe("b");
  h.record("x");
  expect(h.canRedo()).toBe(false);
  expect(h.undo()).toBe("b");
});

it("ignores duplicate snapshots and caps depth", () => {
  const h = createHistory(2);
  ["a", "a", "b", "c", "d"].forEach(s => h.record(s));
  expect(h.undo()).toBe("c");
  expect(h.undo()).toBe("b");
  expect(h.undo()).toBeNull();
});
