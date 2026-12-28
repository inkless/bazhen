// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { openSwitch, switchTo, switchedTo } from "./project-switch.fixture.ts";
import { EVERY } from "../../shell/project.tsx";
import { ProjectSwitch } from "./ProjectSwitch.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
// happy-dom's document isn't an instance of its window's Document, by which React Aria looks for focus.
Object.assign(globalThis, { Document: document.constructor });

let unmount = () => {};
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
});

const LARK = { id: "1", name: "lark" };
const FERN = { id: "2", name: "fern" };
const NONE = { id: "3", name: "No project" };

/** The switch at `first`, and every id picked in it. */
function draw(projects: readonly (typeof LARK)[], first: string) {
  const element = document.body.appendChild(document.createElement("div"));
  const root = createRoot(element);
  const picked: string[] = [];
  function Switch() {
    const [selected, select] = useState(first);
    const onSelect = (id: string) => {
      picked.push(id);
      select(id);
    };
    return createElement(ProjectSwitch, { projects, selected, onSelect });
  }
  act(() => root.render(createElement(Switch)));
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  return { element, picked };
}

const list = () => document.querySelector("[role=listbox]");

/** Lets a list that opens or closes move focus, which it does some frames later. */
const frame = () => act(() => new Promise((resolve) => setTimeout(resolve, 50)));

describe("ProjectSwitch", () => {
  it("offers every project first, then the others in their order, marking the one picked", () => {
    draw([LARK, NONE, FERN], "2");
    expect(switchedTo()).toBe("fern");
    expect(openSwitch()).toEqual(["All projects", "lark", "No project", "fern"]);
    expect(list()?.querySelector("[aria-selected=true]")?.textContent).toBe("fern");
  });

  it("picks one, closes, and gives focus back to its button", async () => {
    const { element, picked } = draw([LARK, FERN], EVERY.id);
    expect(switchedTo()).toBe("All projects");
    switchTo("fern");
    await frame();
    switchTo("All projects");
    await frame();
    expect([picked, switchedTo(), list()]).toEqual([["2", EVERY.id], "All projects", null]);
    expect(document.activeElement).toBe(element.querySelector("button"));
  });

  it("leaves the filter alone where the keyboard would cover the list", async () => {
    vi.stubGlobal("matchMedia", (query: string) => ({
      matches: query === "(pointer: coarse)",
      addEventListener: () => undefined,
    }));
    const { element } = draw([LARK, FERN], EVERY.id);
    // As a finger presses: a click alone is a screen reader's.
    const touch = { bubbles: true, pointerType: "touch", width: 20, height: 20, detail: 1 };
    const button = element.querySelector("button");
    act(() => {
      button?.dispatchEvent(new PointerEvent("pointerdown", touch));
      button?.dispatchEvent(new PointerEvent("pointerup", touch));
      button?.dispatchEvent(new MouseEvent("click", touch));
    });
    await frame();
    const filter = document.querySelector(".select-filter input");
    expect([document.activeElement === filter, list()?.isConnected]).toEqual([false, true]);
  });

  it("is not there where there is one project", () => {
    expect(draw([LARK], EVERY.id).element.textContent).toBe("");
  });
});
