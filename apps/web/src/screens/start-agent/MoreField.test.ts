// @vitest-environment happy-dom
import { type HarnessId, LaunchAgentRequest, type PermissionMode } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { MoreField } from "./MoreField.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** Unfolds the field for `harness`, and gives each choice pressed: its words and its mode. */
function pressEach(harness: HarnessId) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const picked: (PermissionMode | null)[] = [];
  const draw = (mode: PermissionMode | null) =>
    createElement(MoreField, {
      harness,
      mode,
      isDisabled: false,
      onMode: (next) => {
        picked.push(next);
        root.render(draw(next));
      },
    });
  act(() => root.render(draw(null)));
  act(() => document.querySelector<HTMLElement>("button")?.click());
  const button = document.querySelector("button");
  const group = document.querySelector('[role="radiogroup"]');
  const hint = document.getElementById(group?.getAttribute("aria-describedby") ?? "")?.textContent;
  const labels = [...document.querySelectorAll<HTMLElement>("label")];
  // The first is chosen already, so it is pressed last.
  const chosen: (string | null | undefined)[] = [];
  for (const label of [...labels.slice(1), ...labels.slice(0, 1)]) {
    act(() => label.click());
    chosen.push(document.querySelector("label:has(:checked)")?.textContent);
  }
  const expanded = button?.getAttribute("aria-expanded");
  return {
    picked,
    chosen,
    hint,
    more: [button?.textContent, expanded],
    words: labels.map((label) => label.textContent),
  };
}

/** Whether a launch of `harness` takes each of `modes`. */
const taken = (harness: HarnessId, modes: readonly (PermissionMode | null)[]) =>
  modes.map(
    (permissionMode) =>
      LaunchAgentRequest.safeParse({
        harness,
        cwd: "/src/lark",
        idempotencyKey: "k-1",
        permissionMode,
      }).success,
  );

describe("MoreField", () => {
  it("offers Claude Code the permissions its launch takes, after the default", () => {
    const { picked, words } = pressEach("claude-code");
    expect([words, taken("claude-code", picked.slice(0, -1)), picked.at(-1)]).toEqual([
      ["Default", "Ask first", "Accept edits", "Plan only"],
      [true, true, true],
      null,
    ]);
  });

  it("offers Codex the permissions its launch takes, after the default", () => {
    const { picked, words } = pressEach("codex");
    expect([words, taken("codex", picked.slice(0, -1)), picked.at(-1)]).toEqual([
      ["Default", "Ask", "Auto", "Read-only"],
      [true, true, true],
      null,
    ]);
  });

  it("shows the permissions it is given as the ones chosen", () => {
    expect(pressEach("codex").chosen).toEqual(["Ask", "Auto", "Read-only", "Default"]);
  });

  it("says with the choice whose permissions Default gives", () => {
    expect(pressEach("codex").hint).toBe(
      "Default follows how Codex is set up, which may not ask first.",
    );
  });

  it("gives its button words that change, and no state that would contradict them", () => {
    expect(pressEach("codex").more).toEqual(["Fewer options", null]);
  });
});
