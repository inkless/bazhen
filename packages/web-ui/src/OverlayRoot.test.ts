// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { Dialog, Modal } from "react-aria-components";
import { afterEach, describe, expect, it } from "vitest";
import { OverlayRoot } from "./OverlayRoot.tsx";

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/**
 * Opens a dialog on a page with an app root and, when `overlays`, an element for its overlays
 * beside it, and says the id of the body's child that holds the dialog, if any.
 */
function open(overlays: boolean) {
  const app = document.body.appendChild(document.createElement("div"));
  app.id = "root";
  const element = document.body.appendChild(document.createElement("div"));
  element.id = overlays ? "overlays" : "other";
  const root = createRoot(app);
  roots.push(root);
  const dialog = createElement(
    Modal,
    { isOpen: true },
    createElement(Dialog, { "aria-label": "Open" }, "Mounted."),
  );
  act(() => root.render(createElement(OverlayRoot, { container: "overlays" }, dialog)));
  return document.querySelector('[role="dialog"]')?.closest("body > *")?.id ?? "not drawn";
}

describe("OverlayRoot", () => {
  it("mounts an overlay in the page's overlay element, beside the app's root", () => {
    expect(open(true)).toBe("overlays");
  });

  it("mounts an overlay in the body where the page has no overlay element", () => {
    expect(open(false)).toBe("");
  });
});
