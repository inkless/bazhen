// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { ServedKeys } from "../../subjects/keys.ts";
import { AppKeysProvider, useAppKey } from "./AppKeys.tsx";
import { NOTHING_SERVED } from "./bindings.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  vi.restoreAllMocks();
});

/** Presses Ctrl+Shift and the key at `code`, answering whether the app took it. */
function press(key: string, code: string): boolean {
  const event = new KeyboardEvent("keydown", {
    key,
    code,
    ctrlKey: true,
    shiftKey: true,
    cancelable: true,
  });
  return !window.dispatchEvent(event);
}

it("takes the key keys.toml gives an action once it changes, on the one listener", () => {
  const listens = vi.spyOn(window, "addEventListener");
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  let done = 0;
  function Goto() {
    useAppKey("goto", () => done++);
    return null;
  }
  const draw = (served: ServedKeys) =>
    act(() => root.render(createElement(AppKeysProvider, { served }, createElement(Goto))));
  draw(NOTHING_SERVED);
  const before = [press("K", "KeyK"), press("J", "KeyJ"), done];
  draw({ ...NOTHING_SERVED, app: [{ id: "goto", chords: ["mod+j"] }] });
  const after = [press("K", "KeyK"), press("J", "KeyJ"), done];
  expect([before, after]).toEqual([
    [true, false, 1],
    [false, true, 2],
  ]);
  expect(listens.mock.calls.filter(([type]) => type === "keydown")).toHaveLength(1);
});
