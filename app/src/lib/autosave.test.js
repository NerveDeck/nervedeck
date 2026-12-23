import { describe, expect, it, vi } from "vitest";
import { createAutosave } from "./autosave";

const setup = (save) => {
  const log = [];
  const auto = createAutosave({ save, delay: 5, onStatus: (s, e) => log.push(e ? `${s}:${e.message}` : s) });
  return { auto, log };
};

describe("autosave", () => {
  it("keeps a failed edit and saves it on the next flush", async () => {
    const save = vi.fn().mockRejectedValueOnce(new Error("disk full")).mockResolvedValue();
    const { auto, log } = setup(save);
    const doc = { n: 0 };
    auto.open(doc);
    doc.n = 1;
    auto.touch();
    expect(await auto.flush()).toBe(false);
    expect(log.at(-1)).toBe("dirty:disk full");
    expect(await auto.flush()).toBe(true);
    expect(save).toHaveBeenCalledTimes(2);
    expect(log.at(-1)).toBe("saved");
  });

  it("doesn't say saved while a newer edit waits, and never runs two saves at once", async () => {
    const written = [];
    let running = 0;
    const { auto, log } = setup(async (d) => {
      expect(++running).toBe(1);
      written.push(d.n);
      await new Promise((r) => setTimeout(r, 10));
      running--;
    });
    const doc = { n: 1 };
    auto.open(doc);
    auto.touch();
    const first = auto.flush();
    doc.n = 2;
    auto.touch();
    log.length = 0;
    await first;
    expect(log).toContain("dirty");
    expect(log).not.toContain("saved");
    await auto.flush();
    expect(written).toEqual([1, 2]);
    expect(log.at(-1)).toBe("saved");
  });

  it("a flush with nothing unsaved writes nothing", async () => {
    const save = vi.fn().mockResolvedValue();
    const { auto } = setup(save);
    auto.open({ n: 1 });
    expect(await auto.flush()).toBe(true);
    expect(save).not.toHaveBeenCalled();
  });
});
