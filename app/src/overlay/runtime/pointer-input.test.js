import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { PointerInput } from "./pointer-input";

const move = (x, y) => ({ clientX: x, clientY: y, preventDefault() {}, stopPropagation() {} });

describe("PointerInput motion", () => {
  let frames;
  beforeEach(() => {
    frames = [];
    globalThis.requestAnimationFrame = (fn) => frames.push(fn);
  });
  afterEach(() => {
    delete globalThis.requestAnimationFrame;
  });
  const runFrame = () => frames.splice(0).forEach((fn) => fn());

  it("handles the first move at once and the newest one of a frame after it", () => {
    const input = new PointerInput();
    const seen = [];
    input.onUpdateState((s) => seen.push(s.absolutePosition));
    input.onMotionEvent(move(10, 10));
    input.onMotionEvent(move(20, 20));
    input.onMotionEvent(move(30, 30));
    expect(seen).toEqual([{ x: 10, y: 10 }]);
    runFrame();
    // The pointer came to rest at (30, 30): that position is not lost.
    expect(seen).toEqual([{ x: 10, y: 10 }, { x: 30, y: 30 }]);
    runFrame();
    expect(frames).toHaveLength(0);
    input.onMotionEvent(move(40, 40));
    expect(seen.at(-1)).toEqual({ x: 40, y: 40 });
  });

  it("drops a move left over from the previous open", () => {
    const input = new PointerInput();
    const seen = [];
    input.onUpdateState((s) => seen.push(s.absolutePosition));
    input.onMotionEvent(move(10, 10));
    input.onMotionEvent(move(99, 99));
    input.onShowMenu(false);
    runFrame();
    expect(seen).toEqual([{ x: 10, y: 10 }]);
  });
});
