// @vitest-environment happy-dom
import { act, createElement, createRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vitest";
import {
  type DockFit,
  type RoomLayout,
  SPARE_PX,
  dockFit,
  nextLayout,
  useRoomLayout,
} from "./dock-fit.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const TYPING = { keyboard: true, typing: "shell" } as const;
const LEAST = { agent: 200, dock: 150, narrowDock: 180 };
const room = (fit: RoomLayout["fit"], only: RoomLayout["only"] = null) => ({ fit, only });
const fit = (width: number, height: number, before: DockFit | null = null) =>
  dockFit({ width, height }, LEAST, before);

describe("dockFit", () => {
  it.each([
    ["", 600, 350],
    [", its buttons on two lines", 599, 380],
  ])("leaves the dock's place to the person from the height of both%s", (_, width, height) => {
    expect([fit(width, height), fit(width, height - 1) === "choice"]).toEqual(["choice", false]);
  });

  it("sets the dock beside in a room too short for both, from 600px wide", () => {
    expect([fit(600, 300), fit(599, 300)]).toEqual(["beside", "tabs"]);
  });

  it("makes tabs of a room too short even for a dock beside, whatever its width", () => {
    expect([fit(1000, 180), fit(1000, 179)]).toEqual(["beside", "tabs"]);
  });

  it.each<[string, DockFit, DockFit, [number, number], [number, number]]>([
    ["the height of both", "beside", "choice", [1000, 350], [1000, 350 + SPARE_PX]],
    ["the height of a dock beside", "tabs", "beside", [1000, 180], [1000, 180 + SPARE_PX]],
    ["the width of a dock beside", "tabs", "beside", [600, 300], [600 + SPARE_PX, 300]],
  ])("changes a room that grows only once it is past %s", (_, from, to, at, past) => {
    expect([fit(...at, from), fit(...past, from), fit(...at, to)]).toEqual([from, to, to]);
  });
});

describe("nextLayout", () => {
  it("shows only the terminal typed in where the soft keyboard leaves room for one", () => {
    const only = nextLayout(room("choice"), "tabs", TYPING);
    const kept = nextLayout(only, "tabs", { keyboard: true, typing: null });
    expect([only, kept]).toEqual([room("choice", "shell"), room("choice", "shell")]);
  });

  it("shows both terminals again once the soft keyboard goes", () => {
    const only = room("choice", "shell");
    expect(nextLayout(only, "choice", { keyboard: false, typing: null })).toEqual(room("choice"));
  });

  it("keeps tabs as they are while the soft keyboard is up", () => {
    expect(nextLayout(room("tabs"), "beside", TYPING)).toEqual(room("tabs"));
  });

  it("changes to tabs with no soft keyboard to lose", () => {
    const now = { keyboard: false, typing: "shell" } as const;
    expect(nextLayout(room("choice"), "tabs", now)).toEqual(room("tabs"));
  });
});

/** A room of one agent, with its shell typed in, that says in `swaps` when it changes to tabs. */
function Room({ name, compact, swaps }: { name: string; compact: boolean; swaps: string[] }) {
  const [element] = useState(() => createRef<HTMLDivElement>());
  useRoomLayout(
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

describe("useRoomLayout", () => {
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
