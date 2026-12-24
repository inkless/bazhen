// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { type TabItem, Tabs } from "./Tabs.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

afterEach(() => {
  vi.restoreAllMocks();
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const ITEMS = [
  { id: "a", label: "web", name: "web" },
  { id: "b", label: "tests", name: "tests" },
];

/** `items` as tabs that close, the first selected, and what was closed and selected since. */
function closable(items: readonly TabItem[] = ITEMS) {
  const closed: string[] = [];
  const how: string[] = [];
  const picked: string[] = [];
  const opened: string[] = [];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() =>
    root.render(
      createElement(Tabs, {
        label: "Shells",
        items,
        selected: "a",
        onSelect: (id: string) => picked.push(id),
        onOpen: (id: string) => opened.push(id),
        onClose: (id: string, by: string) => {
          closed.push(id);
          how.push(by);
        },
        actions: createElement("button", null, "New"),
      }),
    ),
  );
  picked.length = 0;
  return { closed, how, picked, opened };
}

const tab = (name: string) =>
  [...document.querySelectorAll<HTMLElement>("[role=tab]")].find((t) =>
    t.textContent?.includes(name),
  );

/** Presses Delete on the focused element, or tells of it held down. */
const pressDelete = (repeat = false) =>
  act(() => {
    document.activeElement?.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Delete", bubbles: true, cancelable: true, repeat }),
    );
  });

/** Clicks `on` with a mouse, as a browser tells of it: the `nth` click of a run. */
function click(on: Element | null | undefined, nth = 1) {
  const init = { bubbles: true, cancelable: true, button: 0, detail: nth };
  const pointer = { ...init, pointerId: 1, pointerType: "mouse", width: 1, height: 1 };
  act(() => {
    on?.dispatchEvent(new PointerEvent("pointerdown", pointer));
    on?.dispatchEvent(new MouseEvent("mousedown", init));
    on?.dispatchEvent(new PointerEvent("pointerup", pointer));
    on?.dispatchEvent(new MouseEvent("mouseup", init));
    on?.dispatchEvent(new MouseEvent("click", init));
  });
}

describe("Tabs that close", () => {
  it("closes the tab whose × is clicked, without selecting it", () => {
    const { closed, picked } = closable();
    click(tab("tests")?.querySelector(".tab-close"));
    const byClose = [...picked];
    click(tab("tests"));
    expect([closed, byClose, picked]).toEqual([["b"], [], ["b"]]);
  });

  it("closes the focused tab on Delete", () => {
    const { closed } = closable();
    act(() => tab("web")?.focus());
    pressDelete();
    expect(closed).toEqual(["a"]);
  });

  it("closes no tab but the selected one on Delete, which goes to that one first", () => {
    const { closed } = closable();
    act(() => tab("tests")?.focus());
    pressDelete();
    const first = [[...closed], document.activeElement === tab("web")];
    pressDelete();
    expect([first, closed]).toEqual([[[], true], ["a"]]);
  });

  it("says whether a press or a key closed it", () => {
    const { how } = closable();
    act(() => tab("web")?.focus());
    pressDelete();
    click(tab("web")?.querySelector(".tab-close"));
    expect(how).toEqual(["key", "press"]);
  });

  it("closes one tab however long Delete is held", () => {
    const { closed } = closable();
    act(() => tab("web")?.focus());
    pressDelete();
    pressDelete(true);
    act(() => tab("tests")?.focus());
    pressDelete(true);
    pressDelete(true);
    expect(closed).toEqual(["a"]);
  });

  it("closes one tab on a double click, though the next moves under it", () => {
    const { closed } = closable();
    click(tab("web")?.querySelector(".tab-close"));
    click(tab("tests")?.querySelector(".tab-close"), 2);
    expect(closed).toEqual(["a"]);
  });

  it("offers no close of a tab that can't be closed now", () => {
    const { closed } = closable([{ id: "a", label: "web", closes: false }, ...ITEMS.slice(1)]);
    act(() => tab("web")?.focus());
    pressDelete();
    const named = [...document.querySelectorAll("button")].map((b) => b.textContent);
    expect([closed, named, document.querySelectorAll(".tab-close").length]).toEqual([
      [],
      ["New"],
      1,
    ]);
  });

  it("draws no list, which would take focus, once no tab is left", () => {
    closable([]);
    const roles = ["tablist", "tabpanel"].map((role) => document.querySelector(`[role=${role}]`));
    expect([roles, document.querySelector("button")?.textContent]).toEqual([[null, null], "New"]);
  });

  it("offers a screen reader the selected tab's close as a button outside the tab list", () => {
    const { closed } = closable();
    const button = [...document.querySelectorAll("button")].find(
      (b) => b.textContent === "Close web",
    );
    act(() => button?.click());
    expect([closed, button?.closest("[role=tablist]")]).toEqual([["a"], null]);
  });

  it("brings the selected tab into view, as a long row pans", () => {
    const scrolled = vi.spyOn(Element.prototype, "scrollIntoView");
    closable();
    expect(scrolled.mock.contexts).toContain(tab("web"));
  });

  it("keeps its actions out of the tab list", () => {
    closable();
    const action = [...document.querySelectorAll("button")].find((b) => b.textContent === "New");
    expect([action?.isConnected, action?.closest("[role=tablist]")]).toEqual([true, null]);
  });
});

/** Tells the focused element of `key`, down or up. */
const pressed = (type: string, name: string) =>
  act(() => {
    const init = { key: name, code: name, bubbles: true, cancelable: true };
    document.activeElement?.dispatchEvent(new KeyboardEvent(type, init));
  });

describe("Tabs that open", () => {
  it("opens the tab clicked, the selected one too, but not one an arrow moves to", () => {
    const { opened, picked } = closable();
    act(() => tab("web")?.focus());
    pressed("keydown", "ArrowRight");
    pressed("keyup", "ArrowRight");
    const byArrow = [...opened];
    click(tab("tests"));
    click(tab("web"));
    expect([picked[0], byArrow, opened]).toEqual(["b", [], ["b", "a"]]);
  });

  it("opens the focused tab on Enter", () => {
    const { opened } = closable();
    act(() => tab("web")?.focus());
    pressed("keydown", "Enter");
    pressed("keyup", "Enter");
    expect(opened).toEqual(["a"]);
  });

  it("opens no tab whose × is clicked", () => {
    const { opened } = closable();
    click(tab("tests")?.querySelector(".tab-close"));
    expect(opened).toEqual([]);
  });
});

/** What the down arrow picks from the first of the tabs laid out so. */
const moved = (orientation: "horizontal" | "vertical") => {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const picked: string[] = [];
  const props = { label: "Regions", items: ITEMS, selected: "a", orientation };
  act(() =>
    root.render(createElement(Tabs, { ...props, onSelect: (id: string) => picked.push(id) })),
  );
  picked.length = 0;
  act(() => tab("web")?.focus());
  pressed("keydown", "ArrowDown");
  act(() => root.unmount());
  return picked;
};

describe("Tabs one under another", () => {
  it("move by the up and down arrows, which do nothing to tabs in a row", () => {
    expect([moved("horizontal"), moved("vertical")]).toEqual([[], ["b"]]);
  });
});
