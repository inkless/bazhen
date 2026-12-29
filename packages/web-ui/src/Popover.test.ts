// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { Popover, type PopoverProps } from "./Popover.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
// happy-dom's document isn't an instance of its window's Document, by which React Aria looks for the
// focus that is inside a popover, and takes it for the popover where it finds none.
Object.assign(globalThis, { Document: document.constructor });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** Lets focus go where it should, which takes React Aria two frames. */
const settle = () =>
  act(async () => {
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });

const shown = () => document.querySelector("[role=dialog]");

/** The words of what names `element`. */
const nameOf = (element: Element | null) =>
  document.getElementById(element?.getAttribute("aria-labelledby") ?? "")?.textContent;

/** A button of the screen's own, which has focus, and a list under it that the screen opens. */
function screen() {
  const button = document.body.appendChild(document.createElement("button"));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const draw = (isOpen: boolean) => {
    const props: PopoverProps = {
      title: "Files",
      under: { current: button },
      isOpen,
      onOpenChange: draw,
      children: createElement("a", { href: "/notes.md" }, "notes.md"),
    };
    root.render(createElement(Popover, { ...props }));
  };
  const open = async (isOpen: boolean) => {
    act(() => draw(isOpen));
    await settle();
  };
  button.focus();
  return { button, open };
}

async function pressEscape() {
  const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
  act(() => void document.activeElement?.dispatchEvent(escape));
  await settle();
}

describe("a Popover that the screen opens", () => {
  it("is named by its heading, takes focus, and gives it back to its button on Escape", async () => {
    const { button, open } = screen();
    await open(false);
    expect(shown()).toBeNull();
    await open(true);
    expect(nameOf(shown())).toBe("Files");
    expect(shown()?.contains(document.activeElement)).toBe(true);
    await pressEscape();
    expect(shown()).toBeNull();
    expect(document.activeElement).toBe(button);
  });
});
