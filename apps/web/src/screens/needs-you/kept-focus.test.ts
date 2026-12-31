// @vitest-environment happy-dom
import { type KeyboardEvent, act, createElement, useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PartContext, usePart } from "../../shell/keys/part.ts";
import type { NamedTask } from "../../subjects/tasks.ts";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import type { NeedRow } from "../../subjects/needs-you.ts";
import { SETTLE_MS } from "../../shell/keys/wait.ts";
import { useKeptFocus } from "./kept-focus.ts";
import { mounted, needRow } from "./needs.fixture.ts";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
});

/** The keys that answer, which wait. */
const TABLE = ["a", "d", "enter"].map((key) => ({ id: key, chords: [key], waits: true as const }));
const NO_TASKS = new Map<string, NamedTask>();

type ScreenProps = {
  open: readonly NeedRow[] | undefined;
  onKeyDown?: (event: Pick<KeyboardEvent, "key">) => void;
  hook?: (early: (id: string) => boolean) => void;
};

const NONE: readonly NeedRow[] = [];
const rowsOf = (open: readonly NeedRow[]) => open.map((row) => ({ row, ended: false }));

/** A row that takes each of those keys itself: `onKeyDown` is told of them and of all others. */
function Row({ id, onKeyDown }: { id: string; onKeyDown: ScreenProps["onKeyDown"] | undefined }) {
  const does = (key: string) => () => onKeyDown?.({ key });
  const { part } = usePart(() => ({ a: does("a"), d: does("d"), enter: does("enter") }), {
    table: TABLE,
  });
  return createElement(
    "div",
    { "data-need": id, id, tabIndex: -1, onKeyDown, ...part },
    createElement("button", { id: `${id}-button` }),
  );
}

function Screen({ open = NONE, onKeyDown, hook, ...rest }: ScreenProps & { loading?: boolean }) {
  const [drawn, setDrawn] = useState({ open, rows: rowsOf(open) });
  if (drawn.open !== open) setDrawn({ open, rows: rowsOf(open) });
  const kept = useKeptFocus(rest.loading === true ? undefined : drawn.rows, NO_TASKS);
  const { part, inside } = usePart(() => ({}), { table: TABLE });
  hook?.(kept.early);
  const rows = open.map(({ id }) => createElement(Row, { key: id, id, onKeyDown }));
  return createElement(
    "section",
    { ...kept.screen, ...part },
    createElement(
      PartContext,
      { value: inside },
      createElement(ScrollPane, { label: "Rows" }, rows),
    ),
  );
}

/** A screen of rows; `show` draws those named, giving the id or class of what has focus after. */
function screen() {
  const { render } = mount();
  const got: string[] = [];
  const onKeyDown = (event: Pick<KeyboardEvent, "key">) => {
    got.push(event.key);
  };
  const show = (...ids: string[]) => {
    render(createElement(Screen, { open: ids.map((id) => needRow(id)), onKeyDown }));
    const held = document.activeElement;
    return [held?.id, held?.className];
  };
  return { show, got };
}

/** Presses `key` where focus is, `at` this time on the page's clock; whether it does what it does. */
function press(key: string, at: number) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  Object.defineProperty(event, "timeStamp", { value: at });
  act(() => void document.activeElement?.dispatchEvent(event));
  return !event.defaultPrevented;
}

const focus = (id: string) => act(() => document.getElementById(id)?.focus());

describe("useKeptFocus", () => {
  it("moves focus on as its row leaves: to the next, else the one before, else the scroll pane", () => {
    const { show } = screen();
    show("a", "b", "c");
    focus("b-button");
    expect([show("new", "a", "c"), show("new", "a"), show()]).toEqual([
      ["c", ""],
      ["a", ""],
      ["", "bz-scroll-pane"],
    ]);
  });

  it("keeps the acting keys from a row given focus, until a while after the last it was kept from", () => {
    const { show, got } = screen();
    show("a", "b");
    focus("a");
    press("a", performance.now() + SETTLE_MS);
    show("b");
    const given = performance.now();
    const beats = [0.5, 1, 1.5].map((n) => given + n * SETTLE_MS - 10);
    for (const at of beats) press("a", at);
    expect(got).toEqual(["a"]);
    press("d", given + 3 * SETTLE_MS);
    expect(got).toEqual(["a", "d"]);
  });

  it("keeps them from every row for the whole wait, whatever else is pressed and wherever focus goes", () => {
    const { show, got } = screen();
    show("a", "b", "c");
    focus("a");
    show("b", "c");
    const given = performance.now();
    press("a", given + 10);
    press("j", given + 20);
    focus("c");
    press("d", given + 30);
    press("k", given + 40);
    focus("b");
    press("a", given + 50);
    expect(got).toEqual(["j", "k"]);
    press("a", given + 60 + SETTLE_MS);
    expect(got).toEqual(["j", "k", "a"]);
  });

  it("keeps Enter from a row and its buttons for that while, and no key that answers nothing", () => {
    const { show, got } = screen();
    show("a", "b");
    focus("a");
    show("b");
    const given = performance.now();
    const does = ["b-button", "b"].map((id) => {
      focus(id);
      return ["Enter", "x"].map((key) => press(key, given + 10));
    });
    expect([does, got]).toEqual([
      [
        [false, true],
        [false, true],
      ],
      ["x", "x"],
    ]);
  });

  it("keeps them from it still as a modifier goes down, the first half of the same press", () => {
    const { show, got } = screen();
    show("a", "b");
    focus("a");
    show("b");
    press("Control", performance.now());
    press("a", performance.now());
    expect(got).toEqual(["Control"]);
  });

  it("leaves focus that had gone from a row before it left", () => {
    const { show } = screen();
    show("a", "b");
    focus("a");
    act(() => document.getElementById("a")?.blur());
    show("b");
    expect(document.activeElement).toBe(document.body);
  });
});

/** A loading screen of rows on a clock the test sets; `held` names which of `ids` a press skips. */
function pressed() {
  const clock = { at: 1000 };
  vi.spyOn(performance, "now").mockImplementation(() => clock.at);
  const { render, element } = mount();
  const got: string[] = [];
  const onKeyDown = (event: Pick<KeyboardEvent, "key">) => {
    got.push(event.key);
  };
  const given: ((id: string) => boolean)[] = [];
  const hook = (early: (id: string) => boolean) => {
    given.push(early);
  };
  const draw = (ids: readonly string[] | undefined) =>
    render(
      createElement(Screen, {
        open: ids?.map((id) => needRow(id)),
        loading: ids === undefined,
        onKeyDown,
        hook,
      }),
    );
  draw(undefined);
  const pane = element.querySelector<HTMLElement>(".bz-scroll-pane");
  /** The pane's scroll: `to` is the person's, and setting `top` alone is a draw's, unheard yet. */
  const scroll = {
    top: 0,
    to(top: number) {
      this.top = top;
      act(() => void pane?.dispatchEvent(new Event("scroll")));
    },
  };
  Object.defineProperty(pane, "scrollTop", { get: () => scroll.top });
  const show = (...ids: string[]) => draw(ids);
  const held = (...ids: string[]) => ids.filter((id) => given.at(-1)?.(id) === true);
  return { clock, got, scroll, show, held };
}

describe("useKeptFocus, of clicks and taps", () => {
  it("holds nothing on the first draw of a loaded list, nor on one that changes no row's place", () => {
    const { show, held } = pressed();
    show("a", "b");
    expect(held("a", "b")).toEqual([]);
    show("a", "b");
    expect(held("a", "b")).toEqual([]);
  });

  it("holds the rows below one that closed, and not those above", () => {
    const { show, held } = pressed();
    show("a", "b", "c", "d");
    show("a", "c", "d");
    expect(held("a", "c", "d")).toEqual(["c", "d"]);
  });

  it("holds a new row and every row it pushes down", () => {
    const { show, held } = pressed();
    show("a", "b", "c");
    show("a", "urgent", "b", "c");
    expect(held("a", "urgent", "b", "c")).toEqual(["urgent", "b", "c"]);
  });

  it("holds the first card to arrive on an empty list", () => {
    const { show, held } = pressed();
    show();
    show("a");
    expect(held("a")).toEqual(["a"]);
  });

  it("lets a row go once the wait has passed since it moved, or since the last press it skipped", () => {
    const { clock, show, held } = pressed();
    show("a", "b", "c");
    show("b", "c");
    clock.at += SETTLE_MS - 1;
    expect(held("b")).toEqual(["b"]);
    clock.at += SETTLE_MS - 1;
    expect(held("c")).toEqual(["c"]);
    clock.at += SETTLE_MS;
    expect(held("b", "c")).toEqual([]);
  });

  it("goes on holding a moved row as another change leaves it in place", () => {
    const { clock, show, held } = pressed();
    show("a", "b", "c");
    show("b", "c");
    clock.at += SETTLE_MS - 1;
    show("b");
    show("b", "d");
    expect(held("b", "d")).toEqual(["b", "d"]);
  });

  it("holds every row as one closes and the pane scrolls with it, even back to its top", () => {
    const { scroll, show, held } = pressed();
    show("a", "b", "c");
    scroll.to(100);
    scroll.top = 0;
    show("a", "b");
    expect(held("a", "b")).toEqual(["a", "b"]);
  });

  it("holds every row as focus going on to the next one scrolls the pane", () => {
    const { scroll, show, held } = pressed();
    show("a", "b", "c");
    focus("b");
    const onFocus = () => {
      scroll.top = 100;
    };
    document.addEventListener("focusin", onFocus);
    show("a", "c");
    document.removeEventListener("focusin", onFocus);
    expect(held("a", "c")).toEqual(["a", "c"]);
  });

  it("holds no row above the one that closed in a pane the person had scrolled", () => {
    const { scroll, show, held } = pressed();
    show("a", "b", "c");
    scroll.to(100);
    show("a", "c");
    expect(held("a", "c")).toEqual(["c"]);
  });

  it("restarts the keys' wait by no move and no press it skips", () => {
    const { clock, got, show, held } = pressed();
    show("a", "b", "c");
    focus("a");
    show("b", "c");
    const given = clock.at;
    clock.at += SETTLE_MS - 1;
    show("urgent", "b");
    expect(held("b")).toEqual(["b"]);
    press("a", given + SETTLE_MS);
    expect(got).toEqual(["a"]);
  });

  it("restarts the pointer's wait by no key it keeps from a row", () => {
    const { clock, got, show, held } = pressed();
    show("a", "b");
    focus("a");
    show("b");
    clock.at += SETTLE_MS - 1;
    press("a", clock.at);
    clock.at += 1;
    expect([got, held("b")]).toEqual([[], []]);
  });

  it("goes on holding a moved row as focus goes to it, as a tap's does before it presses", () => {
    const { show, held } = pressed();
    show("a", "b");
    show("b");
    focus("b-button");
    expect(held("b")).toEqual(["b"]);
  });
});
