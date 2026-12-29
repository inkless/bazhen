// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { useReaderWidths } from "./reader-widths.tsx";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
});

type Wanted = Parameters<typeof useReaderWidths>[1];
const ALL: Wanted = { hasFiles: true, hasOutline: false, asks: true, hasAnswers: true };

/** The widths of files and answers in a room of `px`, null for one that isn't there, and which fit. */
function widthsIn(px: number, over: Partial<Wanted> = {}) {
  const room = { current: document.createElement("div") };
  vi.spyOn(room.current, "clientWidth", "get").mockReturnValue(px);
  let seen: ReturnType<typeof useReaderWidths> | undefined;
  function Widths() {
    seen = useReaderWidths(room, { ...ALL, ...over });
    return null;
  }
  mount(() => null).render(createElement(Widths));
  return [seen?.files?.width ?? null, seen?.answers?.width ?? null, seen?.fit];
}

const BOTH = { files: true, answers: true };

describe("useReaderWidths", () => {
  it.each([
    ["a wide room", 1_600, [280, 360, BOTH]],
    ["one that leaves the page its least", 960, [280, 360, BOTH]],
    ["one with less, of which the files give up theirs first", 900, [220, 360, BOTH]],
    ["the narrowest for all three", 840, [200, 320, BOTH]],
    ["one too narrow for the files", 839, [null, 360, { files: false, answers: true }]],
    ["the narrowest for the answers", 620, [null, 300, { files: false, answers: true }]],
    ["one too narrow for either", 619, [null, null, { files: false, answers: false }]],
  ])("shares %s", (_, px, widths) => {
    expect(widthsIn(px)).toEqual(widths);
  });

  it("gives what is put away no room, and says that it would fit", () => {
    expect(widthsIn(900, { hasFiles: false })).toEqual([null, 360, BOTH]);
    unmount();
    expect(widthsIn(900, { hasAnswers: false })).toEqual([280, null, BOTH]);
  });

  it("has no answers beside a page that asks for none", () => {
    expect(widthsIn(1_600, { asks: false })).toEqual([280, null, { files: true, answers: false }]);
  });
});
