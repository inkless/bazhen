import { describe, expect, it } from "vitest";
import type { GridSize } from "../client/terminal-stream.ts";
import { ROOM_HELD_MS, followRoom } from "./room.ts";

const WIDE = { cols: 120, rows: 40 };
const SHORT = { cols: 120, rows: 38 };

/** Timers that run as `advance` reaches them. */
function clock() {
  let now = 0;
  let next = 0;
  const timers = new Map<number, { at: number; run: () => void }>();
  const env = {
    setTimeout: (run: () => void, ms: number) => {
      timers.set(++next, { at: now + ms, run });
      return next;
    },
    clearTimeout: (timer: number) => timers.delete(timer),
  };
  const advance = (ms: number) => {
    now += ms;
    const due = [...timers].filter(([, { at }]) => at <= now);
    for (const [timer, { run }] of due) {
      timers.delete(timer);
      run();
    }
  };
  return { env, advance };
}

function following() {
  const { env, advance } = clock();
  const told: GridSize[] = [];
  return { room: followRoom(env, (size) => told.push(size)), told, advance };
}

/** One that attached with the size it opened with, which the terminal has. */
function attached() {
  const view = following();
  view.room.measured(WIDE);
  view.room.attached(true);
  view.advance(ROOM_HELD_MS);
  view.told.length = 0;
  return view;
}

describe("the room a view has", () => {
  it("is passed on at once until the view first attaches, for its hello", () => {
    const { room, told } = following();
    room.measured(WIDE);
    room.measured(SHORT);
    expect(told).toEqual([WIDE, SHORT]);
  });

  it("is passed on once it has held, so a window being dragged resizes the program once", () => {
    const { room, told, advance } = attached();
    room.measured({ cols: 100, rows: 40 });
    advance(ROOM_HELD_MS - 1);
    room.measured(SHORT);
    advance(ROOM_HELD_MS - 1);
    const early = [...told];
    advance(1);
    expect([early, told]).toEqual([[], [SHORT]]);
  });

  it("isn't passed on for a banner that comes and goes with the daemon", () => {
    const { room, told, advance } = attached();
    room.attached(false);
    room.measured(SHORT);
    advance(ROOM_HELD_MS);
    room.attached(true);
    room.measured(WIDE);
    advance(ROOM_HELD_MS);
    expect(told).toEqual([WIDE]);
  });

  it("is passed on after a reattach when it changed for good while the socket was lost", () => {
    const { room, told, advance } = attached();
    room.attached(false);
    room.measured(SHORT);
    room.attached(true);
    advance(ROOM_HELD_MS);
    expect(told).toEqual([SHORT]);
  });
});
