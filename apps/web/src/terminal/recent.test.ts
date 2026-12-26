import { describe, expect, it } from "vitest";
import { RECENT_FOR_MS, RECENT_KEPT, holdRecent } from "./recent.ts";

/** A pool on a clock the test moves, and the names of what it closed. */
function pool() {
  const closed: string[] = [];
  const timers = new Map<number, { at: number; run: () => void }>();
  let now = 0;
  let next = 0;
  const recent = holdRecent<{ name: string; close(): void; busy(): boolean }>({
    setTimeout(run, ms) {
      next += 1;
      timers.set(next, { at: now + ms, run });
      return next;
    },
    clearTimeout: (timer) => void timers.delete(timer),
  });
  return {
    recent,
    closed,
    keep: (name: string, busy = () => false) => {
      recent.keep(name, { name, close: () => void closed.push(name), busy });
      recent.trim();
    },
    pass: (ms: number) => {
      now += ms;
      for (const [timer, { at, run }] of timers) {
        if (at > now) continue;
        timers.delete(timer);
        run();
      }
    },
  };
}

const NAMES = Array.from({ length: RECENT_KEPT }, (_, n) => `t${n}`);

describe("the terminals kept once hidden", () => {
  it("hands one back as it was, once", () => {
    const { recent, closed, keep } = pool();
    keep("a");
    expect([recent.take("a")?.name, recent.take("a"), closed]).toEqual(["a", undefined, []]);
  });

  it("closes the one hidden longest ago when there is one too many", () => {
    const { closed, keep } = pool();
    for (const name of NAMES) keep(name);
    expect(closed).toEqual([]);
    keep("another");
    expect(closed).toEqual(["t0"]);
  });

  it("closes none for being one too many until told to", () => {
    const { recent, closed, keep } = pool();
    for (const name of NAMES) keep(name);
    recent.keep("another", {
      name: "another",
      close: () => void closed.push("another"),
      busy: () => false,
    });
    recent.take("another");
    recent.trim();
    expect(closed).toEqual([]);
  });

  it("closes the oldest that isn't busy, and a busy one once its time is over", () => {
    const { closed, keep, pass } = pool();
    keep("busy", () => true);
    for (const name of NAMES) keep(name);
    const crowded = closed.slice();
    pass(RECENT_FOR_MS);
    expect([crowded, closed.includes("busy")]).toEqual([["t0"], true]);
  });

  it("closes the ones it is told are stale, and no other", () => {
    const { recent, closed, keep } = pool();
    for (const name of ["a:1", "b:1"]) keep(name);
    recent.dropWhere((key) => key.startsWith("a:"));
    expect([closed, recent.take("b:1")?.name]).toEqual([["a:1"], "b:1"]);
  });

  it("counts one shown and hidden again as the newest", () => {
    const { recent, closed, keep } = pool();
    for (const name of NAMES) keep(name);
    recent.take("t0");
    keep("t0");
    keep("another");
    expect(closed).toEqual(["t1"]);
  });

  it("closes one that has been hidden for its time", () => {
    const { closed, keep, pass } = pool();
    keep("a");
    pass(RECENT_FOR_MS - 1);
    expect(closed).toEqual([]);
    pass(1);
    expect(closed).toEqual(["a"]);
  });

  it("starts one's time over each time it is hidden", () => {
    const { recent, closed, keep, pass } = pool();
    keep("a");
    pass(RECENT_FOR_MS - 1);
    recent.take("a");
    keep("a");
    pass(RECENT_FOR_MS - 1);
    expect(closed).toEqual([]);
  });
});
