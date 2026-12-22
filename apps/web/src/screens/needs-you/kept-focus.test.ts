// @vitest-environment happy-dom
import { type KeyboardEvent, act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import type { NeedRow } from "../../subjects/needs-you.ts";
import { SETTLE_MS, useKeptFocus } from "./kept-focus.ts";
import { mounted, needRow } from "./needs.fixture.ts";

const { mount, unmount } = mounted();
afterEach(unmount);

const ACTING = new Set(["a", "d"]);

type ScreenProps = { open: readonly NeedRow[]; onKeyDown?: (event: KeyboardEvent) => void };

function Screen({ open, onKeyDown }: ScreenProps) {
  const rows = open.map(({ id }) =>
    createElement(
      "div",
      { key: id, "data-need": id, id, tabIndex: -1, onKeyDown },
      createElement("button", { id: `${id}-button` }),
    ),
  );
  return createElement(
    "section",
    useKeptFocus(open, ACTING),
    createElement(ScrollPane, { label: "Rows" }, rows),
  );
}

/** A screen of rows; `show` draws those named, giving the id or class of what has focus after. */
function screen() {
  const { render } = mount();
  const got: string[] = [];
  const onKeyDown = (event: KeyboardEvent) => {
    got.push(event.key);
  };
  const show = (...ids: string[]) => {
    render(createElement(Screen, { open: ids.map((id) => needRow(id)), onKeyDown }));
    const held = document.activeElement;
    return [held?.id, held?.className];
  };
  return { show, got };
}

/** Presses `key` where focus is, `at` this time on the page's clock. */
function press(key: string, at: number) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true });
  Object.defineProperty(event, "timeStamp", { value: at });
  act(() => void document.activeElement?.dispatchEvent(event));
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
    press("a", performance.now());
    show("b");
    const given = performance.now();
    const beats = [0.5, 1, 1.5].map((n) => given + n * SETTLE_MS - 10);
    for (const at of beats) press("a", at);
    expect(got).toEqual(["a"]);
    press("d", given + 3 * SETTLE_MS);
    expect(got).toEqual(["a", "d"]);
  });

  it("gives a row its acting keys at once after another key, or once the person gives it focus", () => {
    const { show, got } = screen();
    show("a", "b", "c", "d");
    focus("a");
    show("b", "c", "d");
    press("a", performance.now());
    press("j", performance.now());
    press("a", performance.now());
    show("c", "d");
    press("d", performance.now());
    focus("d");
    press("d", performance.now());
    expect(got).toEqual(["j", "a", "d"]);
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
