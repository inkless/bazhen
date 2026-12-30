// @vitest-environment happy-dom
import { act, createElement, useRef } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { FleetLine } from "./line.ts";
import { useLineKeys } from "./line-keys.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

type Line = Pick<FleetLine, "id" | "state">;
const running = (...ids: string[]): Line[] => ids.map((id) => ({ id, state: "running" }));

/** The keys of a list, and the list they are of. */
function useKeyedList(lines: Line[], current: string | undefined) {
  const list = useRef<HTMLElement>(null);
  return { list, ...useLineKeys(list, lines, current) };
}

/** A list of lines as the fleet draws them, a field in place of the one being renamed. */
function List({ lines, current }: { lines: Line[]; current: string | undefined }) {
  const keys = useKeyedList(lines, current);
  const line = ({ id }: Line) =>
    keys.renaming === id
      ? createElement(
          "form",
          { key: id },
          createElement("input", { autoFocus: true }),
          createElement("button", { type: "button", onClick: keys.onRenamed }, "Done"),
        )
      : createElement(
          "div",
          { key: id, "data-agent": id },
          createElement(
            "button",
            { type: "button", className: "agent-line-open", tabIndex: id === keys.stop ? 0 : -1 },
            id,
          ),
        );
  const { list, onFocus, onKeyDown } = keys;
  return createElement("section", { ref: list, onFocus, onKeyDown }, lines.map(line));
}

function draw(lines: Line[], current?: string) {
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  const show = (now: Line[], open?: string) =>
    act(() => root.render(createElement(List, { lines: now, current: open })));
  show(lines, current);
  const stops = () =>
    [...container.querySelectorAll('button[tabindex="0"]')].map((e) => e.textContent);
  const focus = (id: string) =>
    act(() => [...container.querySelectorAll("button")].find((e) => e.textContent === id)?.focus());
  return { container, show, stops, focus };
}

/** Presses `key` where focus is, giving what holds focus after. */
function press(key: string, held: KeyboardEventInit = {}) {
  const init = { key, bubbles: true, cancelable: true, ...held };
  act(() => void document.activeElement?.dispatchEvent(new KeyboardEvent("keydown", init)));
  return document.activeElement?.textContent;
}

describe("useLineKeys", () => {
  it("moves focus by the arrows, going round, and to an end by Home and End", () => {
    const { focus } = draw(running("a", "b", "c"));
    focus("a");
    const keys = ["ArrowUp", "ArrowDown", "ArrowDown", "ArrowUp", "End", "ArrowDown", "Home"];
    expect(keys.map((key) => press(key))).toEqual(["c", "a", "b", "a", "c", "a", "a"]);
  });

  it("stays put on J and K, which step through a screen's list alone", () => {
    const { focus } = draw(running("a", "b", "c"));
    focus("b");
    expect([press("j"), press("k")]).toEqual(["b", "b"]);
  });

  it("leaves a key with a modifier alone", () => {
    const { focus } = draw(running("a", "b"));
    focus("a");
    const held = [{ ctrlKey: true }, { altKey: true }, { metaKey: true }, { shiftKey: true }];
    expect(held.map((keys) => press("ArrowDown", keys))).toEqual(["a", "a", "a", "a"]);
  });

  it("is one tab stop: the first line, or the open agent's, or the line last focused", () => {
    const { show, stops, focus } = draw(running("a", "b", "c"));
    const at = [stops()];
    show(running("a", "b", "c"), "b");
    at.push(stops());
    focus("c");
    at.push(stops());
    expect(at).toEqual([["a"], ["b"], ["c"]]);
  });

  it("keeps its tab stop as the lines reorder, and moves it on once its line has gone", () => {
    const { show, stops, focus } = draw(running("a", "b", "c"));
    focus("b");
    show(running("b", "c", "a"));
    const at = [stops()];
    show(running("c", "a"));
    at.push(stops());
    expect(at).toEqual([["b"], ["c"]]);
  });

  it("moves its tab stop to an agent opened from elsewhere", () => {
    const { show, stops, focus } = draw(running("a", "b", "c"), "a");
    focus("c");
    show(running("a", "b", "c"), "b");
    expect(stops()).toEqual(["b"]);
  });

  it("renames a line on F2, giving focus back to it once done", () => {
    const { container, focus } = draw(running("a", "b"));
    focus("b");
    press("F2");
    const field = document.activeElement?.tagName;
    act(() => container.querySelector<HTMLElement>("form button")?.click());
    expect([field, document.activeElement?.textContent]).toEqual(["INPUT", "b"]);
  });

  it("leaves focus where it went while the name was being saved", () => {
    const { container, focus } = draw(running("a", "b"));
    focus("b");
    press("F2");
    focus("a");
    act(() => container.querySelector<HTMLElement>("form button")?.click());
    expect(document.activeElement?.textContent).toBe("a");
  });

  it("leaves a key pressed in the rename field to it", () => {
    const { container, focus } = draw(running("a", "b"));
    focus("a");
    press("F2");
    press("Home");
    expect(document.activeElement).toBe(container.querySelector("input"));
  });

  it("renames no agent that has ended", () => {
    const { container, focus } = draw([{ id: "a", state: "closed" }]);
    focus("a");
    press("F2");
    expect(container.querySelector("form")).toBeNull();
  });
});
