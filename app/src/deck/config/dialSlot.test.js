import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => []) }));

const { ensureSlotCells, itemTypesOf, newSlotKind, setLayout, slotAccepts, slotItems, wrapDialAction, SLOT_CELLS, singleAction, opensInside } = await import("./dialSlot");

const cell = (id, type) => ({ id, label: id, icon: "gauge", kind: { type, plugin: "p", action_type: id } });

describe("dial slot containers", () => {
  it("holds dial actions in single and stack, keys in wheel and trigger", () => {
    expect(itemTypesOf("single")).toEqual(["dial"]);
    expect(slotAccepts("stack", "dial")).toBe(true);
    expect(slotAccepts("stack", "key")).toBe(false);
    expect(slotAccepts("wheel", "key")).toBe(true);
    expect(slotAccepts("trigger", "dial")).toBe(false);
  });

  it("is a 64-cell grid like a folder; the layout says which cells count", () => {
    const k = newSlotKind("wheel");
    expect(k.slices).toHaveLength(64);
    k.slices[1] = cell("a", "key");
    k.slices[8] = cell("b", "key");
    k.slices[5] = cell("hidden", "key"); // not a wheel tile
    expect(slotItems(k).map((c) => c.id)).toEqual(["a", "b"]);
    const t = newSlotKind("trigger");
    t.slices[0] = cell("l", "key");
    t.slices[2] = cell("r", "key");
    expect(slotItems(t).map((c) => c?.id ?? null)).toEqual(["l", null, "r"]);
    expect(SLOT_CELLS.wheel).toHaveLength(8);
  });

  it("changing the layout keeps the actions that still fit, moved to the new cells", () => {
    const k = newSlotKind("stack");
    k.slices[0] = cell("1", "dial");
    k.slices[3] = cell("2", "dial");
    setLayout(k, "single");
    expect(slotItems(k).map((c) => c.id)).toEqual(["1"]);
    setLayout(k, "wheel");
    expect(slotItems(k)).toEqual([]);
    const w = newSlotKind("wheel");
    for (const [i, n] of [0, 1, 2, 3].entries()) w.slices[SLOT_CELLS.wheel[i]] = cell(String(n), "key");
    setLayout(w, "trigger");
    expect(slotItems(w).map((c) => c.id)).toEqual(["0", "1", "2"]);
  });

  it("a dial action dropped on a dial position becomes a single slot holding it", () => {
    const wrapped = wrapDialAction({ id: "x", label: "Volume", icon: "volume", kind: { type: "dial", plugin: "p", action_type: "vol", inputs: { a: 1 } } });
    expect(wrapped.kind).toMatchObject({ type: "dial_slot", layout: "single" });
    expect(wrapped.kind.slices[0]).toMatchObject({ id: "x", label: "Volume", kind: { type: "dial", action_type: "vol", inputs: { a: 1 } } });
    const b = { id: "b", kind: { type: "key" } };
    expect(wrapDialAction(b)).toBe(b);
  });

  it("turns a slot from before (kind.items) into cells, keeping each action's own icon and label", () => {
    const old = { type: "dial_slot", layout: "wheel", items: [{ cid: "c1", type: "key", label: "One", icon: "rocket", plugin: "p", action_type: "launch", inputs: { app: "a" } }, { cid: "c2", type: "key", label: "Two", icon: "moon", plugin: "p", action_type: "launch" }] };
    expect(slotItems(old).map((c) => c.id)).toEqual(["c1", "c2"]);
    ensureSlotCells(old);
    expect(old.items).toBeUndefined();
    expect(old.slices[0]).toMatchObject({ id: "c1", label: "One", icon: "rocket", kind: { type: "key", action_type: "launch", inputs: { app: "a" } } });
    expect(old.slices[1]).toMatchObject({ id: "c2", icon: "moon" });
  });

  it("a single dial is edited in place: it has its action to show and no screen of its own to open", () => {
    const wrapped = wrapDialAction({ id: "x", label: "Volume", icon: "volume", kind: { type: "dial", plugin: "p", action_type: "vol" } });
    expect(singleAction(wrapped)?.id).toBe("x");
    expect(opensInside(wrapped)).toBe(false);
    // An empty single has no action to edit; a stack, wheel, trigger and folder open.
    expect(singleAction({ id: "s", kind: newSlotKind("single") })).toBeNull();
    for (const layout of ["stack", "wheel", "trigger"]) expect(opensInside({ id: "s", kind: newSlotKind(layout) })).toBe(true);
    expect(opensInside({ id: "f", kind: { type: "folder" } })).toBe(true);
    expect(opensInside({ id: "b", kind: { type: "key" } })).toBe(false);
    expect(singleAction({ id: "s", kind: newSlotKind("stack") })).toBeNull();
  });
});
