// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { keepFieldShown } from "./show-field.ts";

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

/** A list from 100 to 300 px down with a field `top` px down, and what changes the size of it or of what holds it. */
function listed(top: number) {
  const content = document.createElement("div");
  const list = document.createElement("div");
  const field = document.createElement("textarea");
  list.style.overflowY = "auto";
  content.append(list);
  list.append(field);
  document.body.append(content);
  vi.spyOn(list, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 100, 300, 200));
  vi.spyOn(field, "getBoundingClientRect").mockReturnValue(new DOMRect(0, top, 300, 40));
  const told = new Map<Element, () => void>();
  const disconnect = vi.fn<() => void>();
  class Observer {
    readonly tell: () => void;
    constructor(tell: () => void) {
      this.tell = tell;
    }
    observe(part: Element) {
      told.set(part, this.tell);
    }
    disconnect = disconnect;
  }
  vi.stubGlobal("ResizeObserver", Observer);
  list.scrollTop = 50;
  const stop = keepFieldShown(content);
  const resize = (part: "all" | "list" = "all") => {
    told.get(part === "all" ? content : list)?.();
    return list.scrollTop;
  };
  return { field, resize, stop, disconnect };
}

describe("the field typed in, as what holds it changes size", () => {
  it.each([
    ["past its end", 290, 80],
    ["over its top", 70, 20],
    ["in sight", 150, 50],
  ])("is brought to the nearer edge where it is %s", (_, top, to) => {
    const { field, resize } = listed(top);
    field.focus();
    expect(resize()).toBe(to);
  });

  it("is brought there too where the list alone gets smaller, as for a line that comes under it", () => {
    const { field, resize } = listed(290);
    field.focus();
    expect(resize("list")).toBe(80);
  });

  it("moves nothing while no field has the focus, and is let go of", () => {
    const { resize, stop, disconnect } = listed(290);
    expect(resize()).toBe(50);
    stop();
    expect(disconnect).toHaveBeenCalledOnce();
  });
});
