// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { ScrollPane, scrollPaneIn } from "./ScrollPane.tsx";

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** A region drawing `children`, in the document. */
function draw(...children: ReturnType<typeof createElement>[]) {
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  act(() => root.render(createElement("section", null, ...children)));
  return container;
}

describe("ScrollPane", () => {
  it("is a named region in the page's tab order", () => {
    const container = draw(createElement(ScrollPane, { label: "List" }, "rows"));
    const pane = scrollPaneIn(container);
    expect([pane?.getAttribute("role"), pane?.getAttribute("aria-label"), pane?.tabIndex]).toEqual([
      "region",
      "List",
      0,
    ]);
  });

  it("is found as the first pane drawn in a region", () => {
    const container = draw(
      createElement("div", { key: "head" }, "head"),
      createElement(ScrollPane, { label: "First", key: "first" }),
      createElement(ScrollPane, { label: "Second", key: "second" }),
    );
    expect(scrollPaneIn(container)?.getAttribute("aria-label")).toBe("First");
  });

  it("is not found in a region that draws none", () => {
    const container = draw(createElement("div", { key: "body", tabIndex: 0 }, "body"));
    expect(scrollPaneIn(container)).toBeNull();
  });
});
