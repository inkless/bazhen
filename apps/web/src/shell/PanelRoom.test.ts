// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { usePanels } from "../subjects/panels.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { PanelRoom } from "./PanelRoom.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** A room whose terminal keeps 520px, and what opens and sizes the panels in it. */
function drawn() {
  const { Provide } = fakeSubjects();
  let panels: ReturnType<typeof usePanels> | undefined;
  const Panels = () => {
    panels = usePanels();
    return null;
  };
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const room = { element: document.body, leastTerminal: 520 };
  const screen = createElement(PanelRoom, { room, hasLine: true }, createElement(Panels));
  act(() => root.render(createElement(Provide, null, screen)));
  const under = document.querySelector<HTMLElement>(".bz-shell-under-line");
  return {
    change: (how: (all: ReturnType<typeof usePanels>) => void) =>
      act(() => {
        if (panels !== undefined) how(panels);
      }),
    widths: () =>
      ["--panel-width", "--least-terminal"].map((name) => under?.style.getPropertyValue(name)),
  };
}

describe("PanelRoom", () => {
  it("gives the stylesheet the open panel's width, its first until it is resized, and the terminal's least", () => {
    const { change, widths } = drawn();
    const seen = [widths()];
    change((panels) => panels.open("changes", true));
    seen.push(widths());
    change((panels) => panels.size("changes", 640));
    seen.push(widths());
    change((panels) => panels.open("details", true));
    seen.push(widths());
    expect(seen).toEqual([
      ["372px", "520px"],
      ["max(400px, 50%)", "520px"],
      ["640px", "520px"],
      ["372px", "520px"],
    ]);
  });
});
