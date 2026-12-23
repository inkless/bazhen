// @vitest-environment happy-dom
import { type HarnessId, LaunchAgentRequest, type PermissionMode } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { MoreField } from "./MoreField.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  vi.useRealTimers();
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** Unfolds the field for `harness`, and gives each choice pressed: its words and its mode. */
function pressEach(harness: HarnessId) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const picked: (PermissionMode | null)[] = [];
  const { Provide } = fakeSubjects(() => undefined);
  const draw = (mode: PermissionMode | null) =>
    createElement(
      Provide,
      null,
      createElement(MoreField, {
        harness,
        mode,
        cwd: "",
        continued: null,
        isDisabled: false,
        onContinue: () => undefined,
        onMode: (next) => {
          picked.push(next);
          root.render(draw(next));
        },
      }),
    );
  act(() => root.render(draw(null)));
  act(() => document.querySelector<HTMLElement>("button")?.click());
  const button = document.querySelector("button");
  const group = document.querySelector('[role="radiogroup"]');
  const hint = document.getElementById(group?.getAttribute("aria-describedby") ?? "")?.textContent;
  const labels = [...document.querySelectorAll<HTMLElement>('[aria-label="Permissions"] label')];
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
    more: [button?.getAttribute("aria-label"), expanded],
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

const unreadable = () => Promise.reject(new Error("no such folder"));

/** What Conversation says of `cwd`, whose past conversations are `reply`, and what it lets pick. */
async function conversationIn(cwd: string, reply: () => unknown) {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const field = createElement(MoreField, {
    harness: "claude-code",
    mode: null,
    cwd,
    continued: null,
    isDisabled: false,
    onContinue: () => undefined,
    onMode: () => undefined,
  });
  act(() => root.render(createElement(fakeSubjects(reply).Provide, null, field)));
  act(() => document.querySelector<HTMLElement>("button")?.click());
  await act(() => vi.advanceTimersByTimeAsync(300));
  return {
    says: document.querySelector('[role="status"]')?.textContent,
    offers: [
      ...document.querySelectorAll<HTMLInputElement>('[aria-label="Conversation"] input'),
    ].map((input) => !input.disabled),
  };
}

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
    expect(pressEach("codex").more).toEqual([
      "Fewer options: hide permissions and past conversation",
      null,
    ]);
  });

  it("names the folder's last conversation, and offers to go on from it", async () => {
    const last = {
      id: "0190a000-0000-7000-8000-000000000001",
      title: "Fix the parser",
      updatedAt: new Date(Date.now() - 2 * 3_600_000).toISOString(),
      heldBy: null,
    };
    expect(await conversationIn("~/lark", () => ({ sessions: [last] }))).toEqual({
      says: "The last one: Fix the parser, 2h ago.",
      offers: [true, true],
    });
  });

  it("offers no conversation of a folder that has none, and says so", async () => {
    expect(await conversationIn("~/lark", () => ({ sessions: [] }))).toEqual({
      says: "This directory has no past conversation to go on from.",
      offers: [true, false],
    });
  });

  it("offers no conversation of a folder it can't read, and says why", async () => {
    expect(await conversationIn("~/lark", unreadable)).toEqual({
      says: expect.stringContaining("Couldn't read the past conversations"),
      offers: [true, false],
    });
  });
});
