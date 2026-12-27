// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PanelRoom, useHasRoom } from "./PanelRoom.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

const Says = () => createElement("output", null, String(useHasRoom(840)));

describe("useHasRoom", () => {
  it("says whether the room under the line is wide enough, as its width changes", () => {
    const wakes = new Set<() => void>();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        readonly #wake: () => void;
        constructor(wake: () => void) {
          this.#wake = wake;
        }
        observe() {
          wakes.add(this.#wake);
        }
        disconnect() {
          wakes.delete(this.#wake);
        }
      },
    );
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    roots.push(root);
    act(() => root.render(createElement(PanelRoom, { hasLine: true }, createElement(Says))));
    const room = document.querySelector(".bz-shell-under-line");
    const seen = [839, 840, 500].map((width) => {
      Object.defineProperty(room, "clientWidth", { configurable: true, get: () => width });
      act(() => {
        for (const wake of wakes) wake();
      });
      return document.querySelector("output")?.textContent;
    });
    expect(seen).toEqual(["false", "true", "false"]);
  });
});
