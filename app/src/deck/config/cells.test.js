import { describe, expect, it } from "vitest";
import { clearCell, dropItem, insertItem, moveCell } from "./cells";

const grid = () => Array.from({ length: 64 }, (_, i) => ({ id: `e${i}`, kind: { type: "empty" } }));
const key = (id) => ({ id, kind: { type: "key" } });
const types = (s) => s.map((c) => c.kind.type);

describe("deck grid edits", () => {
  it("drops replace, with the back tile guard", () => {
    const s = grid();
    s[0] = { id: "back", kind: { type: "back" } };
    expect(dropItem(s, 0, key("a")).error).toBe("notify_back_locked");
    expect(dropItem(s, 1, key("a"))).toEqual({ idx: 1 });
    expect(dropItem(s, 1, key("b"), { isTypeCard: true }).error).toBe("notify_replace_with_action");
    expect(dropItem(s, 1, key("c"))).toEqual({ idx: 1 });
  });

  it("swaps cells and clears them", () => {
    const s = grid();
    s[0] = key("a");
    s[1] = key("b");
    moveCell(s, 0, 1);
    expect(s[0].id + s[1].id).toBe("ba");
    expect(insertItem(s, key("c"))).toEqual({ idx: 2 });
    clearCell(s, 2);
    expect(types(s).filter((t) => t !== "empty")).toEqual(["key", "key"]);
  });
});
