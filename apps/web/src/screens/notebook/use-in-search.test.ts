// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { useInSearch } from "./use-in-search.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root;

function Page() {
  const { isIn, ...events } = useInSearch();
  return createElement(
    "section",
    { ...events, "data-in": isIn },
    createElement("input", { type: "search" }),
    createElement("div", { className: "opened-last" }, createElement("a", { href: "#a" }, "A")),
    createElement("button", { type: "button" }, "Elsewhere"),
  );
}

beforeEach(() => {
  root = createRoot(document.body.appendChild(document.createElement("div")));
  act(() => root.render(createElement(Page)));
});
afterEach(() => {
  act(() => root.unmount());
  document.body.replaceChildren();
});

const isIn = () => document.querySelector("section")?.dataset["in"] === "true";
const focus = (selector: string) =>
  act(() => document.querySelector<HTMLElement>(selector)?.focus());
const pointer = (type: string) =>
  act(async () => {
    const button = document.querySelector("button");
    button?.dispatchEvent(new PointerEvent(type, { bubbles: true }));
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

describe("useInSearch", () => {
  it("is so in the box and in what stands under it, and not elsewhere on the page", () => {
    const seen = ["input", "a", "button", "input"].map((selector) => {
      focus(selector);
      return isIn();
    });
    expect(seen).toEqual([true, true, false, true]);
  });

  it("ends once nothing on the page has focus", () => {
    focus("input");
    act(() => document.querySelector("input")?.blur());
    expect(isIn()).toBe(false);
  });

  it.each(["pointerup", "pointercancel"])(
    "stays as a press takes focus elsewhere, until its %s",
    async (end) => {
      focus("input");
      await pointer("pointerdown");
      focus("button");
      expect(isIn()).toBe(true);
      await pointer(end);
      expect(isIn()).toBe(false);
    },
  );
});
