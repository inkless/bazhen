// @vitest-environment happy-dom
import { type HarnessId, LaunchAgentRequest, type PermissionMode } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ModelLists } from "../../subjects/models.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { MoreField } from "./MoreField.tsx";
import { CLAUDE_CODE, HARNESSES } from "./start-with.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const UNREAD: ModelLists = { of: () => ({ status: "reading" }), ask: () => undefined };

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
        startWith: HARNESSES.find(({ id }) => id === harness) ?? CLAUDE_CODE,
        mode,
        models: UNREAD,
        model: null,
        onModel: () => undefined,
        offered: null,
        effort: null,
        onEffort: () => undefined,
        cwd: "",
        gone: 0,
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

const LAST = {
  id: "0190a000-0000-7000-8000-000000000001",
  title: "Fix the parser",
  updatedAt: new Date(Date.now() - 2 * 3_600_000).toISOString(),
  heldBy: null,
};
const unreadable = () => Promise.reject(new Error("no such folder"));

/** What Conversation says of `cwd`, whose past conversations are `reply`, and what it lets pick. */
async function conversationIn(cwd: string, reply: () => unknown) {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const field = createElement(MoreField, {
    startWith: CLAUDE_CODE,
    mode: null,
    models: UNREAD,
    model: null,
    onModel: () => undefined,
    offered: null,
    effort: null,
    onEffort: () => undefined,
    cwd,
    gone: 0,
    continued: null,
    isDisabled: false,
    onContinue: () => undefined,
    onMode: () => undefined,
  });
  act(() => root.render(createElement(fakeSubjects(reply).Provide, null, field)));
  act(() => document.querySelector<HTMLElement>("button")?.click());
  await act(() => vi.advanceTimersByTimeAsync(300));
  const group = document.querySelector('[aria-label="Conversation"]');
  return {
    says: document.getElementById(group?.getAttribute("aria-describedby") ?? "")?.textContent,
    offers: [
      ...document.querySelectorAll<HTMLInputElement>('[aria-label="Conversation"] input'),
    ].map((input) => !input.disabled),
  };
}

describe("MoreField", () => {
  it("offers Claude Code the permissions its launch takes, after the default", () => {
    const { picked, words } = pressEach("claude-code");
    expect([words, taken("claude-code", picked.slice(0, -1)), picked.at(-1)]).toEqual([
      ["Default", "Ask first", "Accept edits", "Auto", "Plan only"],
      [true, true, true, true],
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

  it("offers opencode the permissions its launch takes, after the default", () => {
    const { picked, words } = pressEach("opencode");
    expect([words, taken("opencode", picked.slice(0, -1)), picked.at(-1)]).toEqual([
      ["Default", "Ask first", "Accept edits", "Plan only"],
      [true, true, true],
      null,
    ]);
  });

  it("says that opencode's Default may allow more than Auto, and what holds in every choice", () => {
    expect(pressEach("opencode").hint).toBe(
      "Default is your own opencode settings, which may allow more than Claude Code's Auto does. " +
        "With any other choice, what you always allowed in opencode still runs unasked.",
    );
  });

  it("offers no past conversation for opencode, whose agents can't start on one", () => {
    const { more } = pressEach("opencode");
    expect([more, document.querySelector('[aria-label="Conversation"]')]).toEqual([
      ["Fewer options: hide model and permissions", null],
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
      "Fewer options: hide model, effort, permissions and past conversation",
      null,
    ]);
  });

  it("names the folder's last conversation, and offers to go on from it", async () => {
    expect(await conversationIn("~/lark", () => ({ sessions: [LAST] }))).toEqual({
      says: "The last one: Fix the parser, 2h ago.",
      offers: [true, true],
    });
  });

  it("offers no conversation of a folder that has none, and says so", async () => {
    expect(await conversationIn("~/lark", () => ({ sessions: [] }))).toEqual({
      says: "Nothing to continue in this directory yet.",
      offers: [true, false],
    });
  });

  it("says when an agent is on each of the folder's conversations, and offers none", async () => {
    const held = { ...LAST, heldBy: wireId("agent", 1) };
    expect(await conversationIn("~/lark", () => ({ sessions: [held] }))).toEqual({
      says: "An agent is on each of this directory's past conversations.",
      offers: [true, false],
    });
  });

  it("cuts a long title, so the line keeps the room it has", async () => {
    const long = { ...LAST, title: "🪶".repeat(200) };
    const { says } = await conversationIn("~/lark", () => ({ sessions: [long] }));
    expect(says).toBe(`The last one: ${"🪶".repeat(79)}…, 2h ago.`);
  });

  it("offers no conversation of a folder it can't read, and says why", async () => {
    expect(await conversationIn("~/lark", unreadable)).toEqual({
      says: expect.stringContaining("Couldn't read the past conversations"),
      offers: [true, false],
    });
  });
});
