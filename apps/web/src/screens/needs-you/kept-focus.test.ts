// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import type { NeedRow } from "../../subjects/needs-you.ts";
import { useKeptFocus } from "./kept-focus.ts";
import { mounted, needRow } from "./needs.fixture.ts";

const { mount, unmount } = mounted();
afterEach(unmount);

function Screen({ open }: { open: readonly NeedRow[] }) {
  const rows = open.map(({ id }) =>
    createElement(
      "div",
      { key: id, "data-need": id, id, tabIndex: -1 },
      createElement("button", { id: `${id}-button` }),
    ),
  );
  return createElement(
    "section",
    useKeptFocus(open),
    createElement(ScrollPane, { label: "Rows" }, rows),
  );
}

/** A screen of rows; `show` draws those named, giving the id or class of what has focus after. */
function screen() {
  const { render } = mount();
  const show = (...ids: string[]) => {
    render(createElement(Screen, { open: ids.map((id) => needRow(id)) }));
    const held = document.activeElement;
    return [held?.id, held?.className];
  };
  return { show };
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

  it("leaves focus that had gone from a row before it left", () => {
    const { show } = screen();
    show("a", "b");
    focus("a");
    act(() => document.getElementById("a")?.blur());
    show("b");
    expect(document.activeElement).toBe(document.body);
  });
});
