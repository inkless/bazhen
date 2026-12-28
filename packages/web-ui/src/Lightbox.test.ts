// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  Lightbox,
  type LightboxProps,
  LightboxStage,
  type LightboxStageProps,
} from "./Lightbox.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root;
beforeEach(() => {
  // A window 800 by 600, as nothing is laid out here.
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(800);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(600);
  root = createRoot(document.body.appendChild(document.createElement("div")));
});
afterEach(() => {
  act(() => root.unmount());
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

/** Opens a picture of `size` over the page, and answers how often it asked to be closed. */
function open(size: LightboxStageProps["size"] = { width: 1600, height: 600 }, children = "drawn") {
  const onClose = vi.fn<() => void>();
  const stage: LightboxStageProps = { size, children };
  const inside = createElement(LightboxStage, stage);
  const props: LightboxProps = { name: "cart.png", onClose, children: inside };
  act(() => root.render(createElement(Lightbox, props)));
  return () => onClose.mock.calls.length;
}
const stage = () => document.querySelector<HTMLElement>(".lightbox-stage");
const picture = () => document.querySelector<HTMLButtonElement>(".lightbox-picture");
const drawn = () => [picture()?.style.width, picture()?.getAttribute("aria-label")];

/** Tells the stage of two fingers on it, `apart` px from each other. */
function touch(type: string, apart: number) {
  const touches = [0, apart].map((clientX) => ({ clientX, clientY: 0 }));
  act(() => void stage()?.dispatchEvent(Object.assign(new Event(type), { touches })));
}

/** Moves two fingers on the stage from `from` px apart to `to`. */
function pinch(from: number, to: number) {
  touch("touchstart", from);
  touch("touchmove", to);
}

describe("Lightbox", () => {
  it("fits the window, and a press shows its own size and then all of it again", () => {
    open();
    const fits = ["800px", "cart.png, show it at full size"];
    expect(drawn()).toEqual(fits);
    act(() => picture()?.click());
    expect(drawn()).toEqual(["1600px", "cart.png, fit it to the window"]);
    act(() => picture()?.click());
    expect(drawn()).toEqual(fits);
  });

  it("offers no other size of one that is whole at its own", () => {
    open({ width: 80, height: 60 });
    expect([...drawn(), picture()?.disabled]).toEqual(["80px", "cart.png", true]);
  });

  it("is as large as two fingers draw it", () => {
    open();
    pinch(100, 150);
    expect(drawn()[0]).toBe("1200px");
    pinch(100, 10);
    expect(drawn()[0]).toBe("800px");
  });

  it("asks once to be closed, by its button, Escape or a press beside the picture", () => {
    const presses = [
      () => document.querySelector<HTMLElement>('[aria-label="Close"]')?.click(),
      () => stage()?.click(),
      () =>
        document
          .querySelector('[role="dialog"]')
          ?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })),
    ];
    const asked = presses.map((press) => {
      act(() => root.render(null));
      const times = open();
      act(() => void press());
      act(() => void press());
      return times();
    });
    expect(asked).toEqual([1, 1, 1]);
  });

  it("holds words in the place of a picture there is none of", () => {
    open(null, "words");
    expect([picture(), stage()?.textContent]).toEqual([null, "words"]);
  });
});
