// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { AppKeysProvider } from "./keys/AppKeys.tsx";
import { NOTHING_SERVED } from "./keys/bindings.ts";
import { PanelButton, type PanelButtonProps } from "./PanelButton.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

afterEach(() => document.body.replaceChildren());

/** Draws the fleet's button under `chords` for its key, focused as by the keyboard, and reads it. */
function drawn(over: Partial<PanelButtonProps>, chords = ["mod+b"]) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const served = { ...NOTHING_SERVED, app: [{ id: "fleet.toggle", chords }] };
  let presses = 0;
  const props: PanelButtonProps = {
    panel: "Fleet",
    action: "fleet.toggle",
    isOpen: false,
    onToggle: () => (presses += 1),
    ...over,
  };
  act(() =>
    root.render(createElement(AppKeysProvider, { served }, createElement(PanelButton, props))),
  );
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
  return { name, pressed, key, tip, presses };
}

describe("PanelButton", () => {
  it("says what it shows or hides, with its key, and asks for it once a press", () => {
    expect([drawn({}), drawn({ isOpen: true })]).toEqual([
      {
        name: "Fleet",
        pressed: "false",
        key: "Control Shift B",
        tip: "Show Fleet (Ctrl+Shift+B)",
        presses: 1,
      },
      {
        name: "Fleet",
        pressed: "true",
        key: "Control Shift B",
        tip: "Hide Fleet (Ctrl+Shift+B)",
        presses: 1,
      },
    ]);
  });

  it("has a name for a reader where it is an icon alone", () => {
    expect(drawn({ icon: "panel-left" }).name).toBe("Fleet");
  });

  it("says no key where its action has none", () => {
    const { key, tip } = drawn({}, []);
    expect([key, tip]).toEqual([undefined, "Show Fleet"]);
  });
});
