// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import type { ServedKeys } from "../../subjects/keys.ts";
import { AppKeysProvider } from "./AppKeys.tsx";
import { NOTHING_SERVED } from "./bindings.ts";
import { ShortcutList } from "./ShortcutList.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** The list as drawn for Linux with `served` in config.toml: the page's text by selector. */
function drawn(served: ServedKeys, desktop = false) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const list = createElement(ShortcutList, {
    isOpen: true,
    onOpenChange: () => undefined,
    side: "end",
    apple: false,
    desktop,
  });
  act(() => root.render(createElement(AppKeysProvider, { served }, list)));
  return (selector: string) => [...document.querySelectorAll(selector)].map((e) => e.textContent);
}

it("says an action config.toml unbinds has no key", () => {
  const text = drawn({ ...NOTHING_SERVED, app: [{ id: "goto", chords: [] }] });
  expect(text(".shortcut-row")[0]).toBe("Go toNo key");
});

it("names each entry of config.toml that wasn't applied and why, and counts those not shown", () => {
  const text = drawn({
    ...NOTHING_SERVED,
    app: [{ id: "zoom", chords: ["mod+j"] }],
    problems: [{ id: "0", key: "keys.app.Goto", problem: "not a name" }],
    problemCount: 4,
  });
  expect(text(".shortcut-problems > *")).toEqual([
    "Some keys in config.toml were not applied",
    "keys.app.Goto: not a namekeys.app.zoom: this app has no such action",
    "And 3 more.",
  ]);
});

it("says nothing of config.toml when all of it was applied", () => {
  expect(drawn(NOTHING_SERVED)(".shortcut-problems")).toEqual([]);
});

it("says some of config.toml may not have been applied when how much can't be read", () => {
  const text = drawn({ ...NOTHING_SERVED, problemCount: null });
  expect(text(".shortcut-problems > *")).toEqual([
    "Some keys in config.toml may not have been applied: what wasn't can't be read.",
  ]);
});

it("says there may be more problems than those named when how many can't be read", () => {
  const problems = [{ id: "0", key: "keys.app.Goto", problem: "not a name" }];
  const text = drawn({ ...NOTHING_SERVED, problems, problemCount: null });
  expect(text(".shortcut-problems > *").at(-1)).toBe("There may be more.");
});

it("draws the chords config.toml binds in terminals, for the platform shown", () => {
  const text = drawn({ ...NOTHING_SERVED, terminal: [{ id: "ctrl+enter", text: "s3cret" }] });
  expect(text(".shortcut-row")).toEqual(
    expect.arrayContaining([
      "New lineShift+EnterShift Enter",
      "Sends your textCtrl+EnterControl Enter",
    ]),
  );
  expect(text(".shortcut-row").join("")).not.toContain("s3cret");
});

it("draws Alt+K before Go to's other key in the desktop window off Apple, and not in a tab", () => {
  const tab = drawn(NOTHING_SERVED)(".shortcut-row")[0];
  for (const root of roots.splice(0)) act(() => root.unmount());
  expect([tab, drawn(NOTHING_SERVED, true)(".shortcut-row")[0]]).toEqual([
    expect.stringMatching(/^Go toCtrl\+Shift\+KControl Shift K/),
    "Go toAlt+KAlt KCtrl+Shift+KControl Shift K",
  ]);
});

it("draws the projects' keys as a range, read out as one", () => {
  const row = drawn(NOTHING_SERVED)(".shortcut-row").find((text) => text.startsWith("Switch to"));
  expect(row).toBe(
    "Switch to project 1 to 9Ctrl+Shift+1Control Shift 1 to Ctrl+Shift+9Control Shift 9",
  );
});

it("draws both ranges of the projects' keys in the desktop window off Apple", () => {
  const row = drawn(NOTHING_SERVED, true)(".shortcut-row").find((t) => t.startsWith("Switch to"));
  expect(row).toBe(
    "Switch to project 1 to 9Alt+1Alt 1 to Alt+9Alt 9" +
      "Ctrl+Shift+1Control Shift 1 to Ctrl+Shift+9Control Shift 9",
  );
});
