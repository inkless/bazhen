// @vitest-environment happy-dom
import { act, createElement, type ReactElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { AppKeysProvider } from "./keys/AppKeys.tsx";
import { NOTHING_SERVED } from "./keys/bindings.ts";
import { HidePanel, PanelButton, type PanelButtonProps } from "./PanelButton.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

afterEach(() => document.body.replaceChildren());

/** Draws the fleet's button under `chords` for its key, focused as by the keyboard, and reads it. */
function drawn(over: Partial<PanelButtonProps>, chords?: string[]) {
  let presses = 0;
  const props: PanelButtonProps = {
    panel: "Fleet",
    icon: "panel-left",
    label: "Fleet 2",
    action: "fleet.toggle",
    isOpen: false,
    onToggle: () => (presses += 1),
    ...over,
  };
  return { ...read(createElement(PanelButton, props), chords), presses };
}

/** Draws `element`, a button, with `chords` for the fleet's key, and reads and presses it. */
function read(element: ReactElement, chords = ["mod+b"]) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const served = { ...NOTHING_SERVED, app: [{ id: "fleet.toggle", chords }] };
  act(() => root.render(createElement(AppKeysProvider, { served }, element)));
  const button = document.querySelector("button");
  const key = document.getElementById(button?.getAttribute("aria-describedby") ?? "")?.textContent;
  // React Aria shows a tooltip at once for focus the keyboard moved.
  act(() => {
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", bubbles: true }));
    button?.focus();
  });
  const tip = document.querySelector("[role=tooltip]")?.textContent;
  act(() => button?.click());
  const name = button?.getAttribute("aria-label") ?? button?.textContent;
  const pressed = button?.getAttribute("aria-pressed");
  act(() => root.unmount());
  return { name, pressed, key, tip };
}

describe("PanelButton", () => {
  it("says what it shows or hides, with its key, and asks for it once a press", () => {
    expect([drawn({}), drawn({ isOpen: true })]).toEqual([
      {
        name: "Fleet 2",
        pressed: "false",
        key: "Control Shift B",
        tip: "Show Fleet (Ctrl+Shift+B)",
        presses: 1,
      },
      {
        name: "Fleet 2",
        pressed: "true",
        key: "Control Shift B",
        tip: "Hide Fleet (Ctrl+Shift+B)",
        presses: 1,
      },
    ]);
  });

  it("has a name for a reader where it is an icon alone", () => {
    expect(drawn({ label: undefined }).name).toBe("Fleet");
  });

  it("says no key where its action has none", () => {
    const { key, tip } = drawn({}, []);
    expect([key, tip]).toEqual([undefined, "Show Fleet"]);
  });
});

describe("HidePanel", () => {
  it("says what it hides, with the panel's key, and asks for it once a press", () => {
    let hides = 0;
    const onHide = () => (hides += 1);
    const seen = read(createElement(HidePanel, { panel: "Fleet", action: "fleet.toggle", onHide }));
    expect([seen, hides]).toEqual([
      {
        name: "Hide Fleet",
        pressed: null,
        key: "Control Shift B",
        tip: "Hide Fleet (Ctrl+Shift+B)",
      },
      1,
    ]);
  });
});
