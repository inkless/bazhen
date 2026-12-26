// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FolderLine } from "./FolderLine.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

afterEach(() => {
  vi.restoreAllMocks();
});

/** What the line shows of `folder` where `room` characters fit it. */
function shown(folder: string, room: number) {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(room);
  vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockImplementation(function (
    this: HTMLElement,
  ) {
    return this.textContent.length;
  });
  const box = document.createElement("div");
  const root = createRoot(box);
  act(() => root.render(createElement(FolderLine, { folder })));
  const line = box.querySelector("span");
  const seen = [line?.textContent, line?.title];
  act(() => root.unmount());
  return seen;
}

describe("FolderLine", () => {
  it("shows a folder whole where it fits", () => {
    expect(shown("~/src/lark", 10)).toEqual(["~/src/lark", "~/src/lark"]);
  });

  it("loses as few whole folders off the start as make it fit, and keeps the whole in its title", () => {
    const folder = "/var/deep/down/in/services/journal";
    expect([shown(folder, 24), shown(folder, 18), shown(folder, 3)]).toEqual([
      ["…/in/services/journal", folder],
      ["…/services/journal", folder],
      ["…/journal", folder],
    ]);
  });
});
