import { vi } from "vitest";

/** How high each line is laid out. */
export const LINE = 40;

/** Lays the agents' lines in `box` out from its top, `LINE` high each; it shows five of them. */
export function layOut(box: HTMLElement) {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const at = [...box.querySelectorAll("[data-agent]")].indexOf(this);
    return at === -1
      ? new DOMRect(0, 0, 300, 5 * LINE)
      : new DOMRect(0, at * LINE - box.scrollTop, 300, LINE);
  });
}
