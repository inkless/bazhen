// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { ResizeEdge } from "./ResizeEdge.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** An edge of a region of 372px that can have 320 to 600, and each size it was given since. */
function drawn(side: "start" | "end" | "top" = "start") {
  const given: (number | "reset")[] = [];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() =>
    root.render(
      createElement(ResizeEdge, {
        label: "Width",
        side,
        size: 372,
        least: 320,
        most: 600,
        onResize: (size) => given.push(size),
        onReset: () => given.push("reset"),
      }),
    ),
  );
  return given;
}

const edge = () => document.querySelector<HTMLElement>("[role=separator]");
const width = () => Number(edge()?.getAttribute("aria-valuenow"));
const line = () => edge()?.querySelector<HTMLElement>(".resize-edge-line")?.style.translate;

/** The pointer pressed, moved or let go at `x` and `y`; anywhere on the page but as it is pressed. */
function pointer(type: "pointerdown" | "pointermove" | "pointerup", x: number, y = 0) {
  const event = new PointerEvent(type, {
    bubbles: true,
    cancelable: true,
    button: 0,
    pointerId: 1,
  });
  Object.defineProperties(event, { pageX: { value: x }, pageY: { value: y } });
  act(() => void (type === "pointerdown" ? edge() : window)?.dispatchEvent(event));
}

const key = (type: "keydown" | "keyup", name: string) =>
  act(() => void edge()?.dispatchEvent(new KeyboardEvent(type, { key: name, bubbles: true })));

describe("ResizeEdge", () => {
  it("moves its line alone as it is dragged, and gives the width once, as it is let go", () => {
    const given = drawn();
    pointer("pointerdown", 1000);
    pointer("pointermove", 980);
    pointer("pointermove", 940);
    const during = [line(), width(), given.length];
    pointer("pointerup", 940);
    expect([during, given, line()]).toEqual([["-60px", 432, 0], [432], "0px"]);
  });

  it("stays at a limit until the pointer is back from past it", () => {
    const given = drawn();
    pointer("pointerdown", 1000);
    const seen = [600, 700, 800, 1200].map((at) => {
      pointer("pointermove", at);
      return width();
    });
    pointer("pointerup", 1200);
    expect([seen, given]).toEqual([[600, 600, 572, 320], [320]]);
  });

  it("gives no width where it is let go as it was", () => {
    const given = drawn();
    pointer("pointerdown", 1000);
    pointer("pointermove", 950);
    pointer("pointermove", 1000);
    pointer("pointerup", 1000);
    expect(given).toEqual([]);
  });

  it("goes a step with each arrow, and gives the width as the key is let go", () => {
    const given = drawn();
    for (const name of ["ArrowLeft", "ArrowLeft", "ArrowLeft", "ArrowRight"]) key("keydown", name);
    const during = [width(), given.length];
    key("keyup", "ArrowLeft");
    expect([during, given]).toEqual([[404, 0], [404]]);
  });

  it("goes up and down at the top of a region, by the pointer and by the keys", () => {
    const given = drawn("top");
    pointer("pointerdown", 500, 1000);
    pointer("pointermove", 400, 960);
    const during = [line(), width(), edge()?.getAttribute("aria-orientation")];
    pointer("pointerup", 400, 960);
    for (const name of ["ArrowUp", "ArrowUp", "ArrowDown"]) key("keydown", name);
    key("keyup", "ArrowDown");
    expect([during, given]).toEqual([
      ["0 -40px", 412, "horizontal"],
      [412, 388],
    ]);
  });

  it("makes a region larger the other way at its end, by the pointer and by the keys", () => {
    const given = drawn("end");
    pointer("pointerdown", 500);
    pointer("pointermove", 540);
    const during = [line(), width(), edge()?.getAttribute("aria-orientation")];
    pointer("pointerup", 540);
    for (const name of ["ArrowRight", "ArrowRight", "ArrowLeft"]) key("keydown", name);
    key("keyup", "ArrowLeft");
    expect([during, given]).toEqual([
      ["40px", 412, "vertical"],
      [412, 388],
    ]);
  });

  it("is reset by a double click", () => {
    const given = drawn();
    act(() => void edge()?.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
    expect(given).toEqual(["reset"]);
  });

  it("leaves focus where it was as it is pressed", () => {
    drawn();
    const pressed = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
    act(() => void edge()?.dispatchEvent(pressed));
    expect(pressed.defaultPrevented).toBe(true);
  });
});
