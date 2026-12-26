// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { watchCut } from "./cut.ts";
import { sized } from "./sizes.fixture.ts";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("watchCut", () => {
  it("tells at once whether the text is cut, again at each change of size, and no more once stopped", () => {
    const text = { height: 40 };
    const resized = sized(
      () => text.height,
      () => 40,
    );
    const told: boolean[] = [];
    const [box, within] = [document.createElement("div"), document.createElement("div")];
    const stop = watchCut(box, within, (isCut) => told.push(isCut));
    text.height = 41;
    resized();
    stop();
    resized();
    expect(told).toEqual([false, true]);
  });
});
