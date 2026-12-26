// @vitest-environment happy-dom
import { act, createElement, use } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { ServedKeys } from "../../subjects/keys.ts";
import { NO_CHANGES } from "../../terminal/keymap.ts";
import { DeviceKeysContext, KeyMapContext } from "../../terminal/streams.ts";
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

it("takes the key config.toml gives an action once it changes, on the one listener", () => {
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

/** What terminals' keys send on `platform`, as each of `files` in turn is served. */
function keyMapsOn(platform: string, own: Record<string, string>, ...files: ServedKeys[]) {
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue(`Mozilla/5.0 (${platform})`);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: unknown[] = [];
  const device = Object.keys(own).length === 0 ? NO_CHANGES : new Map(Object.entries(own));
  function Reader() {
    seen.push(Object.fromEntries(use(KeyMapContext)));
    return null;
  }
  return files.map((each) => {
    const app = createElement(AppKeysProvider, { served: each }, createElement(Reader));
    act(() => root.render(createElement(DeviceKeysContext, { value: device }, app)));
    return seen.at(-1);
  });
}

it("gives terminals the keys of the platform the page runs on", () => {
  expect([
    keyMapsOn("Macintosh; Intel Mac OS X 10_15_7", {}, NOTHING_SERVED),
    keyMapsOn("X11; Linux x86_64", {}, NOTHING_SERVED),
  ]).toEqual([[{ "shift+enter": "\x1b\r", "meta+.": "\x1b" }], [{ "shift+enter": "\x1b\r" }]]);
});

/** config.toml with Shift+Enter unbound, and Ctrl+J and Ctrl+K sending `text`. */
const served = (text: string) => ({
  ...NOTHING_SERVED,
  terminal: [
    { id: "shift+enter", text: null },
    { id: "ctrl+j", text },
    { id: "ctrl+k", text },
  ],
});

it("gives terminals config.toml's keys as they change, under the device's own", () => {
  expect(keyMapsOn("X11; Linux x86_64", { "ctrl+k": "mine" }, served("a"), served("b"))).toEqual([
    { "ctrl+j": "a", "ctrl+k": "mine" },
    { "ctrl+j": "b", "ctrl+k": "mine" },
  ]);
});

it("gives terminals the device's own keys as they change, over config.toml's", () => {
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: unknown[] = [];
  function Reader() {
    seen.push(use(KeyMapContext).get("ctrl+j"));
    return null;
  }
  const file = served("file");
  for (const own of [NO_CHANGES, new Map([["ctrl+j", "mine"]]), new Map([["ctrl+j", null]])]) {
    const app = createElement(AppKeysProvider, { served: file }, createElement(Reader));
    act(() => root.render(createElement(DeviceKeysContext, { value: own }, app)));
  }
  expect(seen).toEqual(["file", "mine", undefined]);
});
