// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { PluginRow } from "../subjects/plugins.ts";
import { pluginRow, pluginsBody } from "../subjects/plugins.fixture.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { SettingsLink } from "./IconLink.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** What the way to Settings says now, and whether it is marked. */
const now = () => [
  document.querySelector("a")?.textContent,
  document.querySelector(".bz-shell-icon-dot") !== null,
];

/** `now` before the daemon answers, then as it serves each list. */
function seen(...served: readonly (readonly PluginRow[])[]) {
  const fake = fakeSubjects();
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(SettingsLink))));
  const before = now();
  const after = served.map((plugins) => {
    act(() => fake.view(1, pluginsBody(plugins)));
    return now();
  });
  return [before, ...after];
}

const PLAIN = ["Settings", false];
const MARKED = ["Settings, a plugin waits to be confirmed", true];

/** How the way to Settings is marked on the page at `path`. */
function markedAt(path: string) {
  window.history.replaceState(null, "", path);
  seen();
  return [...document.querySelectorAll("a")].at(-1)?.getAttribute("aria-current");
}

describe("the way to Settings", () => {
  it("is marked current on the pages that open from there, and not elsewhere", () => {
    expect(
      ["/settings", "/settings/plugins", "/presets", "/presets/lead", "/spending", "/tasks"].map(
        markedAt,
      ),
    ).toEqual(["page", "true", "true", "true", "true", null]);
  });

  it("is marked, with no count, while plugins wait to be confirmed", () => {
    const [one, two] = [pluginRow(), pluginRow({ id: "page-me", state: "changed" })];
    expect(seen([one, two], [one], [])).toEqual([PLAIN, MARKED, MARKED, PLAIN]);
  });

  it("isn't marked for a plugin that waits for nothing", () => {
    const states = ["confirmed", "stopped", "unusable", "missing"] as const;
    expect(seen(states.map((state) => pluginRow({ id: state, state })))).toEqual([PLAIN, PLAIN]);
  });
});
