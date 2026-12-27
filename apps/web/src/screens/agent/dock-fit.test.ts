// @vitest-environment happy-dom
import { act, createElement, createRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vitest";
import { SPARE_PX, hasHeight, nextFit, useDockFit } from "./dock-fit.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const LEAST = { agent: 200, dock: 150 };
const TYPING = { keyboard: true, typing: "shell" } as const;
const BOTH = { hasHeight: true, only: null };
const NEITHER = { hasHeight: false, only: null };

/** Whether there is room at the least height for both and a px less, and with the spare one more. */
const at = (had: boolean | null) =>
  [349, 350, 349 + SPARE_PX, 350 + SPARE_PX].map((height) => hasHeight(height, LEAST, had));

describe("hasHeight", () => {
  it("is of a room with the height of both, and of one that grows only with some to spare", () => {
    expect([at(null), at(true), at(false)]).toEqual([
      [false, true, true, true],
      [false, true, true, true],
      [false, false, false, true],
    ]);
  });
});

describe("nextFit", () => {
  it("shows only the terminal typed in where the soft keyboard leaves room for one", () => {
    const only = nextFit(BOTH, false, TYPING);
    const kept = nextFit(only, false, { keyboard: true, typing: null });
    expect([only, kept]).toEqual([
      { hasHeight: true, only: "shell" },
      { hasHeight: true, only: "shell" },
    ]);
  });

  it("shows both terminals again once the soft keyboard goes", () => {
    const only = { hasHeight: true, only: "shell" } as const;
    expect(nextFit(only, true, { keyboard: false, typing: null })).toEqual(BOTH);
  });

  it("puts the dock away with no soft keyboard to lose, or where it was away before", () => {
    expect([
      nextFit(BOTH, false, { keyboard: false, typing: "shell" }),
      nextFit(NEITHER, false, TYPING),
      nextFit(null, false, TYPING),
    ]).toEqual([NEITHER, NEITHER, NEITHER]);
  });
});

/** A room of one agent, with its shell typed in, that says in `swaps` when it changes to tabs. */
function Room({ name, compact, swaps }: { name: string; compact: boolean; swaps: string[] }) {
  const [element] = useState(() => createRef<HTMLDivElement>());
  useDockFit(
    { agentId: "agent", element, compact },
    {
      typing: () => "shell",
      onSwap: () => {
        swaps.push(name);
        return null;
      },
      onSwapped: () => undefined,
    },
  );
  return createElement("div", { ref: element });
}

describe("useDockFit", () => {
  it("hands a room on to the first of two drawn in its place", () => {
    const root = createRoot(document.createElement("div"));
    const swaps: string[] = [];
    const draw = (names: string[], compact: boolean) =>
      act(() =>
        root.render(names.map((name) => createElement(Room, { key: name, name, compact, swaps }))),
      );
    draw(["wide"], false);
    draw(["first", "second"], true);
    act(() => root.unmount());
    expect(swaps).toEqual(["first"]);
  });
});
