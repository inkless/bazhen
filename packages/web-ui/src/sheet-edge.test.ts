// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { toEdge } from "./sheet-edge.ts";

/** A sheet sliding from `position`, drawn at `left` to `right` across the window, with `style`. */
function sheet(position: string, left: number, right: number, style: Partial<CSSStyleDeclaration>) {
  const element = document.createElement("div");
  element.dataset["position"] = position;
  Object.assign(element.style, style);
  element.getBoundingClientRect = () =>
    DOMRect.fromRect({ x: left, y: 0, width: right - left, height: window.innerHeight });
  document.body.append(element);
  return element;
}

describe("toEdge", () => {
  it("rests a sheet with a margin on the edge it slides from at that margin, not the window's", () => {
    window.innerWidth = 1000;
    const drawer = sheet("left", 76, 420, { marginLeft: "76px" });
    const panel = sheet("right", 580, 976, { marginRight: "24px" });
    expect([toEdge(drawer, "in"), toEdge(panel, "in")]).toEqual([
      { left: 0, top: 0 },
      { left: 0, top: 0 },
    ]);
  });
});
