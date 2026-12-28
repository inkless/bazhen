// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { treeRoom } from "./page-tree.fixture.ts";
import { PageTree, type PageTreeRow } from "./PageTree.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
let takeRoom: () => void;

beforeEach(() => {
  takeRoom = treeRoom();
  // A row that takes focus from the tree does so a frame later.
  vi.stubGlobal("requestAnimationFrame", (run: () => void) => {
    run();
    return 0;
  });
});
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  takeRoom();
  vi.unstubAllGlobals();
});

const LOADING: PageTreeRow = { is: "note", id: "tasks/LK-9/ note", label: "Loading" };

const ROWS: readonly PageTreeRow[] = [
  {
    is: "folder",
    id: "tasks/",
    label: "tasks",
    rows: [
      { is: "folder", id: "tasks/LK-9/", lead: "LK-9", label: "Keep the cart", rows: [LOADING] },
      { is: "page", id: "tasks/a.md", label: "a.md", href: "/notebook/tasks/a.md" },
      { is: "action", id: "more", label: "Show 200 older" },
    ],
  },
  { is: "off", id: "target/", label: "target", aside: "not shown" },
  { is: "page", id: "plan.md", label: "plan.md", href: "/notebook/plan.md" },
];

/** The tree with none of its folders open but `first`, at the page `current`, and what was asked of it since. */
function drawn({ first = [], current = null }: { first?: string[]; current?: string | null } = {}) {
  const asked: string[] = [];
  const Shown = () => {
    const [open, setOpen] = useState<ReadonlySet<string>>(new Set(first));
    return createElement(PageTree, {
      label: "Files",
      rows: ROWS,
      open,
      onOpenChange: setOpen,
      current,
      onGo: (href) => asked.push(href),
      onAction: (id) => asked.push(id),
    });
  };
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(Shown)));
  return asked;
}

const rows = () => [...document.querySelectorAll<HTMLElement>("[role=row]")];
const texts = () => rows().map((row) => row.textContent);
const row = (text: string) => {
  const found = rows().find((one) => one.textContent === text);
  if (found === undefined) throw new Error(`no row "${text}"`);
  return found;
};
/** The text of the row that has focus. */
const held = () => document.activeElement?.closest("[role=row]")?.textContent ?? null;

function press(key: string) {
  act(() => {
    for (const type of ["keydown", "keyup"]) {
      const event = new KeyboardEvent(type, { key, bubbles: true, cancelable: true });
      document.activeElement?.dispatchEvent(event);
    }
  });
  return held();
}

/** A click as an assistive technology makes one, or with `init` as a pointer does with a key held. */
const click = (element: Element | null, init: MouseEventInit = {}) => {
  const event = new MouseEvent("click", { bubbles: true, cancelable: true, ...init });
  act(() => void element?.dispatchEvent(event));
  return event;
};

describe("PageTree", () => {
  it("opens a folder in place with a click anywhere on its row, and closes it again", () => {
    drawn();
    expect(texts()).toEqual(["tasks", "targetnot shown", "plan.md"]);
    click(row("tasks"));
    expect(texts()).toEqual([
      "tasks",
      "LK-9Keep the cart",
      "a.md",
      "Show 200 older",
      "targetnot shown",
      "plan.md",
    ]);
    expect(rows().map((one) => one.getAttribute("aria-level"))).toEqual([
      "1",
      "2",
      "2",
      "2",
      "1",
      "1",
    ]);
    click(row("tasks"));
    expect(texts()).toHaveLength(3);
  });

  it("says of a folder whether it is open, and of one that is off that it can't be", () => {
    drawn({ first: ["tasks/", "target/"] });
    const said = rows().map((one) => [
      one.getAttribute("aria-expanded"),
      one.getAttribute("aria-disabled"),
    ]);
    expect(said).toEqual([
      ["true", null],
      ["false", null],
      [null, null],
      [null, null],
      [null, "true"],
      [null, null],
    ]);
    expect(row("targetnot shown").querySelector("a, button")).toBeNull();
  });

  it("goes to a page in place, and leaves a click for another tab to the browser", () => {
    const asked = drawn();
    const link = row("plan.md").querySelector("a");
    expect(link?.getAttribute("href")).toBe("/notebook/plan.md");
    expect(click(link).defaultPrevented).toBe(true);
    const elsewhere = click(link, { ctrlKey: true });
    elsewhere.preventDefault();
    expect(asked).toEqual(["/notebook/plan.md"]);
  });

  it("marks the page that is open, and only that", () => {
    drawn({ first: ["tasks/"], current: "/notebook/tasks/a.md" });
    const marked = [...document.querySelectorAll("[aria-current=page]")];
    expect(marked.map((one) => one.textContent)).toEqual(["a.md"]);
  });

  it("does what a row that is no page and no folder is for", () => {
    const asked = drawn({ first: ["tasks/"] });
    click(row("Show 200 older"));
    expect(asked).toEqual(["more"]);
  });

  it("is walked by the arrows, which open a folder, go into it and out, and pass over what is off", () => {
    drawn();
    act(() => row("tasks").focus());
    expect([press("ArrowRight"), rows().length]).toEqual(["tasks", 6]);
    expect(press("ArrowRight")).toBe("LK-9Keep the cart");
    expect(press("ArrowDown")).toBe("a.md");
    expect(press("ArrowDown")).toBe("Show 200 older");
    expect(press("ArrowDown")).toBe("plan.md");
    expect(press("ArrowUp")).toBe("Show 200 older");
    expect(press("ArrowUp")).toBe("a.md");
    expect(press("ArrowLeft")).toBe("tasks");
    expect([press("ArrowLeft"), rows().length]).toEqual(["tasks", 3]);
    expect(press("End")).toBe("plan.md");
    expect(press("Home")).toBe("tasks");
  });
});
