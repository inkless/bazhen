// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { ASKED_EVENT, answerAsked, pressesOf } from "./frame-keys.ts";
import { appKeyHandlers } from "./listen.ts";

const BINDINGS = [
  { action: "back", chords: ["mod+["] },
  { action: "agent.next", chords: ["mod+arrowdown"] },
  { action: "details.toggle", chords: ["mod+alt+b"] },
  { action: "shortcuts", chords: ["mod+/", "?"] },
  { action: "shell.next", chords: ["mod+alt+arrowright"] },
];

/** The handlers of every action but the shells', as with no other shell to step to. */
function handlersOf() {
  const handlers = appKeyHandlers(() => undefined);
  for (const { action } of BINDINGS.slice(0, -1)) handlers.register(action, () => undefined);
  return handlers;
}

/** What the page answers the desktop app. */
function asked() {
  const event = new CustomEvent<string[]>(ASKED_EVENT, { detail: [] });
  window.dispatchEvent(event);
  return event.detail;
}

describe("pressesOf", () => {
  it("names the presses the app does something on now by where their keys sit, and none that types", () => {
    expect([false, true].map((apple) => pressesOf(handlersOf(), BINDINGS, apple))).toEqual([
      ["ctrl+shift+BracketLeft", "ctrl+shift+arrowdown", "ctrl+alt+shift+KeyB", "ctrl+shift+Slash"],
      ["meta+BracketLeft", "meta+arrowdown", "alt+meta+KeyB", "meta+Slash"],
    ]);
  });
});

describe("answerAsked", () => {
  it("adds its presses to those the desktop app asks for, until it is stopped", () => {
    const stops = [["a"], ["b", "c"]].map((presses) => answerAsked(window, () => presses));
    const all = asked();
    stops[0]?.();
    const left = asked();
    stops[1]?.();
    expect([all, left, asked()]).toEqual([["a", "b", "c"], ["b", "c"], []]);
  });
});
