import { act } from "react";
import { vi } from "vitest";

/**
 * Gives every text the height `text` answers and every box the height `box` does, as a page laid
 * out would, until the test's mocks are put back. Answers what tells those watching of a change.
 */
export function sized(text: (of: Element) => number, box: (of: Element) => number) {
  const watching = new Set<() => void>();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly #seen: () => void;
      constructor(seen: () => void) {
        this.#seen = seen;
      }
      observe() {
        watching.add(this.#seen);
      }
      disconnect() {
        watching.delete(this.#seen);
      }
    },
  );
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockImplementation(function (this: Element) {
    return text(this);
  });
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function (
    this: HTMLElement,
  ) {
    return box(this);
  });
  return () =>
    act(() => {
      for (const seen of watching) seen();
    });
}

/**
 * Lays each element that fits `selector` on a line of its own, 200 wide, under the one before it,
 * and all else as a box 300 wide, until the test's mocks are put back.
 */
export function stacked(selector: string) {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    if (!this.matches(selector)) return new DOMRect(0, 0, 300, 500);
    const at = [...(this.parentElement?.children ?? [])].indexOf(this);
    return new DOMRect(0, at * 24, 200, 20);
  });
}
