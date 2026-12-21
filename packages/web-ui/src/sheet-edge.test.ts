// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { toEdge } from "./sheet-edge.ts";

/** The box a sheet is drawn in: from `left` to `right` across the window, `top` to `bottom` down it. */
interface Box {
  left: number;
  right: number;
  top?: number;
  bottom?: number;
}

/** A sheet sliding from `position`, drawn in `box`, with `style`. */
function sheet(position: string, box: Box, style: Partial<CSSStyleDeclaration>) {
  const element = document.createElement("div");
  element.dataset["position"] = position;
  Object.assign(element.style, style);
  const { left, right, top = 0, bottom = window.innerHeight } = box;
  element.getBoundingClientRect = () =>
    DOMRect.fromRect({ x: left, y: top, width: right - left, height: bottom - top });
  document.body.append(element);
  return element;
}

describe("toEdge", () => {
  it("rests a sheet with a margin on the edge it slides from at that margin, not the window's", () => {
    window.innerWidth = 1000;
    window.innerHeight = 800;
    const drawer = sheet("left", { left: 76, right: 420 }, { marginLeft: "76px" });
    const panel = sheet("right", { left: 580, right: 976 }, { marginRight: "24px" });
    const below = sheet(
      "bottom",
      { left: 0, right: 1000, top: 400, bottom: 750 },
      {
        marginBottom: "50px",
      },
    );
    expect([toEdge(drawer, "in"), toEdge(panel, "in"), toEdge(below, "in")]).toEqual([
      { left: 0, top: 0 },
      { left: 0, top: 0 },
      { left: 0, top: 0 },
    ]);
  });

  it("leaves out a margin on an edge the sheet doesn't slide from", () => {
    window.innerWidth = 1000;
    const drawer = sheet("left", { left: 30, right: 374 }, { marginRight: "76px" });
    expect(toEdge(drawer, "in")).toEqual({ left: 30, top: 0 });
  });

  it("takes a sheet wholly past its edge going out, its margin aside", () => {
    window.innerWidth = 1000;
    const drawer = sheet("left", { left: 76, right: 420 }, { marginLeft: "76px" });
    const panel = sheet("right", { left: 580, right: 976 }, { marginRight: "24px" });
    expect([toEdge(drawer, "out"), toEdge(panel, "out")]).toEqual([
      { left: 420, top: 0 },
      { left: -420, top: 0 },
    ]);
  });
});
