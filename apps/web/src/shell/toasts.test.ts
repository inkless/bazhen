// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { type ToastOptions, ToastsProvider, useToast } from "./toasts.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** Draws `node` into a page of its own, answering what threw, if anything did. */
function draw(node: Parameters<Root["render"]>[0]) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(node));
}

/** The toasts the page shows, by their message and detail. */
const shown = () => [...document.querySelectorAll(".toast-message")].map((m) => m.textContent);

/** A screen that shows `message` with `options` as it draws, and keeps the key it got. */
function shows(message: string, options: ToastOptions | undefined, keys: string[]) {
  return function Screen() {
    const { show } = useToast();
    if (keys.length === 0) keys.push(show(message, options));
    return null;
  };
}

describe("useToast", () => {
  it("shows a screen's toast in the shell's region, and answers its key", () => {
    const keys: string[] = [];
    draw(
      createElement(
        ToastsProvider,
        null,
        createElement(shows("Saved.", { detail: "Two rows." }, keys)),
      ),
    );
    expect([shown(), keys.length, typeof keys[0]]).toEqual([["Saved. Two rows."], 1, "string"]);
  });

  it("keeps each shell's toasts its own", () => {
    const first: string[] = [];
    draw(createElement(ToastsProvider, null, createElement(shows("One.", undefined, first))));
    draw(createElement(ToastsProvider, null, null));
    expect(shown()).toEqual(["One."]);
  });
});
