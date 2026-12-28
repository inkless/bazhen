import { describe, expect, it } from "vitest";
import { type Box, dragging, movedTo } from "./dragging.ts";

const BOXES: readonly Box[] = [
  { id: "a", top: 100, bottom: 160 },
  { id: "b", top: 170, bottom: 230 },
  { id: "c", top: 240, bottom: 300 },
];
/** What a tile taken at `from` is told to do on the way through `ys`. */
const dragged = (from: number, ...ys: readonly number[]) => {
  const told: [string, number][] = [];
  const drag = dragging((id, to) => told.push([id, to]));
  drag.down(from, BOXES);
  for (const y of ys) drag.to(y);
  drag.up();
  drag.to(0);
  return told;
};

describe("a tile dragged in the strip", () => {
  it("takes the place of each one whose middle it passes, and back, until it is let go", () => {
    expect(dragged(130, 199, 201, 271, 199)).toEqual([
      ["a", 1],
      ["a", 2],
      ["a", 0],
    ]);
    expect(dragged(290, 129)).toEqual([["c", 0]]);
  });

  it("is none where nothing that can move is", () => {
    expect(dragged(165, 300)).toEqual([]);
    expect(dragged(50, 300)).toEqual([]);
  });
});

describe("one moved among others", () => {
  it("is at its new place, with the others in their order", () => {
    expect(movedTo(["a", "b", "c", "d"], 0, 2)).toEqual(["b", "c", "a", "d"]);
    expect(movedTo(["a", "b", "c", "d"], 3, 0)).toEqual(["d", "a", "b", "c"]);
    expect(movedTo(["a", "b"], 5, 0)).toEqual(["a", "b"]);
  });
});
