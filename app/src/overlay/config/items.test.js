import { describe, expect, it } from "vitest";
import { containsId, itemFromPayload, pathFolders, ringItems, withFreshIds } from "./items";

const tree = () => ({
  items: [
    { id: "a", kind: { type: "key" } },
    { id: "f", kind: { type: "folder", items: [
      { id: "g", kind: { type: "folder", items: [{ id: "deep", kind: { type: "multi", actions: [{ cid: "c1" }] } }] } },
    ] } },
  ],
});

describe("editor tree", () => {
  it("walks ring paths and breadcrumbs", () => {
    const p = tree();
    expect(ringItems(p, []).map((i) => i.id)).toEqual(["a", "f"]);
    expect(ringItems(p, ["f", "g"]).map((i) => i.id)).toEqual(["deep"]);
    expect(ringItems(p, ["a"])).toBeNull();
    expect(pathFolders(p, ["f", "g"]).map((i) => i.id)).toEqual(["f", "g"]);
  });

  it("copies with fresh item ids and step cids", () => {
    const [, folder] = withFreshIds(tree().items);
    const deep = folder.kind.items[0].kind.items[0];
    expect(folder.id).not.toBe("f");
    expect(deep.id).not.toBe("deep");
    expect(deep.kind.actions[0].cid).not.toBe("c1");
  });

  it("refuses moving a folder into itself", () => {
    const f = tree().items[1];
    expect(containsId(f, "deep")).toBe(true);
    expect(containsId(f, "a")).toBe(false);
  });

  it("builds items from palette type payloads and drops unknown ones", () => {
    const folder = itemFromPayload("slice-type:folder", { folder: "Folder" }, []);
    expect(folder.kind).toEqual({ type: "folder", items: [] });
    expect(folder.label).toBe("Folder");
    expect(itemFromPayload("slice-type:link", {}, [{ id: "p2" }]).kind.profile_id).toBe("p2");
    expect(itemFromPayload("slice-type:hold", {}, [])).toBeNull();
    expect(itemFromPayload("action:nope/missing", {}, [])).toBeNull();
  });
});
