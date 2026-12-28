// @vitest-environment happy-dom
import { act, createElement } from "react";
import { flushSync } from "react-dom";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Sheet, type SheetProps } from "./Sheet.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

afterEach(() => {
  vi.restoreAllMocks();
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/**
 * A sheet opened over a page's text field, which has focus, and what the field was sent. No slide
 * is ever said to be over here, so the sheet is one that is still sliding in.
 */
function slidingIn() {
  const field = document.body.appendChild(document.createElement("textarea"));
  const sent: string[] = [];
  field.addEventListener("keydown", ({ key }) => sent.push(key));
  field.focus();
  const onOpenChange = vi.fn<(isOpen: boolean) => void>();
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const props: SheetProps = {
    title: "Files",
    side: "bottom",
    isOpen: true,
    onOpenChange,
    children: "Text",
  };
  const draw = () => flushSync(() => root.render(createElement(Sheet, { ...props })));
  act(draw);
  return { field, sent, onOpenChange, draw };
}

function press(key: string) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  act(() => {
    document.activeElement?.dispatchEvent(event);
  });
  return event;
}

const sheet = () => document.querySelector("[role=dialog]");

describe("a Sheet that is still sliding in", () => {
  it("closes on Escape, which the page behind it isn't sent", () => {
    const { sent, onOpenChange } = slidingIn();
    press("Escape");
    expect(onOpenChange).toHaveBeenCalledExactlyOnceWith(false);
    expect(sent).toEqual([]);
  });

  it.each(["Tab", "Enter", "y"])(
    "takes focus only once %s is pressed, which the page isn't sent",
    (key) => {
      const { field, sent, onOpenChange } = slidingIn();
      // Moving it sooner would stop the slide on iOS.
      press("Shift");
      expect([document.activeElement === field, sent]).toEqual([true, ["Shift"]]);
      const { defaultPrevented } = press(key);
      expect(sheet()?.contains(document.activeElement)).toBe(true);
      // What the browser does with the key, it does from where focus is by then.
      expect(defaultPrevented).toBe(false);
      expect([sent, onOpenChange.mock.calls]).toEqual([["Shift"], []]);
    },
  );

  it("listens on as the page draws it anew, for a key that does so before it gets here", () => {
    const { sent, draw } = slidingIn();
    // A browser doesn't tell a listener put in another's place while the key is on its way, but
    // happy-dom still tells the one taken away, so what is taken away is looked at.
    const taken = vi.spyOn(document, "removeEventListener");
    act(draw);
    expect(taken.mock.calls.filter(([type]) => type === "keydown")).toEqual([]);
    press("y");
    expect([sheet()?.contains(document.activeElement), sent]).toEqual([true, []]);
  });

  it("leaves a key to what has opened over it, for as long as that is there", () => {
    const { field, onOpenChange } = slidingIn();
    const over = document.body.appendChild(document.createElement("input"));
    over.focus();
    press("y");
    press("Escape");
    expect([document.activeElement === over, onOpenChange.mock.calls]).toEqual([true, []]);
    over.remove();
    field.focus();
    press("Escape");
    expect(onOpenChange).toHaveBeenCalledExactlyOnceWith(false);
  });
});

/** A drawer opened from a touch device's text field, drawn off its edge, and each slide it is given. */
function openedByTouch() {
  vi.spyOn(navigator, "maxTouchPoints", "get").mockReturnValue(5);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(-300, 0, 300, 600),
  );
  const slides = vi.spyOn(Element.prototype, "scrollBy").mockImplementation(() => undefined);
  document.body.appendChild(document.createElement("textarea")).focus();
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const props: SheetProps = {
    title: "Fleet",
    side: "start",
    isOpen: true,
    onOpenChange: () => undefined,
    children: "Agents",
  };
  act(() => root.render(createElement(Sheet, props)));
  const scroller = document.querySelector("[data-sheet-scroll]");
  return { slides, endScroll: () => scroller?.dispatchEvent(new Event("scrollend")) };
}

describe("a Sheet whose scroll ends off its edge", () => {
  it("is slid on only once its slide has started, not as it waits for a touch keyboard", async () => {
    const { slides, endScroll } = openedByTouch();
    endScroll();
    expect(slides.mock.calls).toEqual([]);
    await vi.waitFor(
      async () => {
        // What React Aria's timers set is drawn as each act ends.
        await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
        endScroll();
        expect(slides).toHaveBeenCalledWith({ left: -300, top: 0, behavior: "smooth" });
      },
      { timeout: 3000 },
    );
  });
});
