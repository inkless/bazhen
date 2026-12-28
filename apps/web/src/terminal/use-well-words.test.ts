// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StreamStatus } from "../client/terminal-stream.ts";
import { QUIET_FOR_MS } from "./quiet-return.ts";
import { useWellWords } from "./use-well-words.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const CONNECTING: StreamStatus = { kind: "connecting" };
const ATTACHED: StreamStatus = { kind: "attached", driving: true, driven: null, late: false };

const roots: Root[] = [];
beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  vi.useRealTimers();
});

/** A well that shows a view as it goes through `show`, and each thing it has said. */
function well() {
  const said: (string | null)[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const Well = ({ status }: { status: StreamStatus }) => {
    const words = useWellWords(status);
    if (said.at(-1) !== words || said.length === 0) said.push(words);
    return null;
  };
  return {
    said,
    show: (status: StreamStatus) => act(() => root.render(createElement(Well, { status }))),
  };
}
const pass = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

describe("what a well says while its terminal opens", () => {
  it("is nothing when it opens quickly", () => {
    const { said, show } = well();
    show(CONNECTING);
    pass(299);
    show(ATTACHED);
    pass(1000);
    expect(said).toEqual([null]);
  });

  it("is that it connects once that has taken a while, until it is open", () => {
    const { said, show } = well();
    show(CONNECTING);
    pass(300);
    show(ATTACHED);
    expect(said).toEqual([null, "Connecting…", null]);
  });

  it("is at once that it connects again, where a connection was lost", () => {
    const { said, show } = well();
    show(CONNECTING);
    show({ kind: "reconnecting", why: null });
    expect(said).toEqual([null, "Reconnecting…"]);
  });

  it("is nothing of a connection lost as the page is shown again, unless it stays lost", () => {
    const { said, show } = well();
    show(ATTACHED);
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
    show({ kind: "reconnecting", why: null });
    pass(QUIET_FOR_MS - 1);
    const early = [...said];
    pass(1);
    expect([early, said]).toEqual([[null], [null, "Reconnecting…"]]);
  });
});
