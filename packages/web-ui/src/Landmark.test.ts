// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { Landmark } from "./Landmark.tsx";

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** A landmark named `label`, holding a button named for it. */
const region = (
  as: "nav" | "main" | "aside",
  role: "navigation" | "main" | "complementary",
  label: string,
) => createElement(Landmark, { as, role, label, key: label }, createElement("button", null, label));

/** A rail, a centre and a side panel, each a landmark holding a button named for it. */
function page() {
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  act(() =>
    root.render([
      region("nav", "navigation", "Fleet"),
      region("main", "main", "Centre"),
      region("aside", "complementary", "Details"),
    ]),
  );
  return container;
}

/** Presses F6, with Shift when `back`, where focus is. */
function f6(back = false) {
  const target = document.activeElement ?? document.body;
  act(() => {
    target.dispatchEvent(
      new KeyboardEvent("keydown", { key: "F6", shiftKey: back, bubbles: true, cancelable: true }),
    );
  });
}

/** The landmark focus is in, by its name. */
const inside = () => document.activeElement?.closest("[aria-label]")?.getAttribute("aria-label");

describe("Landmark", () => {
  it("names each region by its role and label", () => {
    const container = page();
    expect(
      [...container.children].map((el) => [
        el.tagName,
        el.getAttribute("role"),
        el.getAttribute("aria-label"),
      ]),
    ).toEqual([
      ["NAV", "navigation", "Fleet"],
      ["MAIN", "main", "Centre"],
      ["ASIDE", "complementary", "Details"],
    ]);
  });

  it("moves focus on F6 to the next region in the page's order, and on Shift+F6 back, round", () => {
    const container = page();
    act(() => container.querySelector("button")?.focus());
    const seen = [inside()];
    f6();
    seen.push(inside());
    f6();
    seen.push(inside());
    f6();
    seen.push(inside());
    f6(true);
    seen.push(inside());
    expect(seen).toEqual(["Fleet", "Centre", "Details", "Fleet", "Details"]);
  });

  it("puts focus where its focus says when F6 comes to a region nothing in it held", () => {
    const container = document.body.appendChild(document.createElement("div"));
    const root = createRoot(container);
    roots.push(root);
    const focus = () => container.querySelector<HTMLElement>("#second")?.focus();
    act(() =>
      root.render([
        region("nav", "navigation", "Fleet"),
        createElement(
          Landmark,
          { as: "main", role: "main", label: "Centre", focus, key: "Centre" },
          createElement("button", { id: "first" }, "First"),
          createElement("button", { id: "second" }, "Second"),
        ),
      ]),
    );
    act(() => container.querySelector("button")?.focus());
    f6();
    expect(document.activeElement?.id).toBe("second");
  });
});
