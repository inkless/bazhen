import { describe, expect, it } from "vitest";
import { FLOOD, newest } from "./newest.ts";

function begin() {
  let time = 0;
  let timers: { at: number; run: () => void }[] = [];
  const handed: string[] = [];
  let floods = 0;
  const say = newest<string>(
    { now: () => time, after: (ms, run) => void timers.push({ at: time + ms, run }) },
    (news) => handed.push(news),
    () => {
      floods += 1;
    },
  );
  return {
    say,
    handed,
    floods: () => floods,
    pass: (ms: number) => {
      time += ms;
      const due = timers.filter(({ at }) => at <= time);
      timers = timers.filter(({ at }) => at > time);
      for (const { run } of due) run();
    },
  };
}

describe("what a page says again and again", () => {
  it("is handed on at once, and then only the newest, ten times a second at most", () => {
    const { say, handed, pass } = begin();
    for (const news of ["a", "b", "c"]) say(news);
    expect(handed).toEqual(["a"]);
    pass(100);
    say("d");
    expect(handed).toEqual(["a", "c"]);
    pass(100);
    pass(100);
    say("e");
    expect(handed).toEqual(["a", "c", "d", "e"]);
  });

  it("is a flood once it comes two hundred times within a second", () => {
    const { say, floods, pass } = begin();
    for (let i = 1; i < FLOOD; i += 1) say("x");
    pass(1_000);
    for (let i = 1; i < FLOOD; i += 1) say("x");
    expect(floods()).toBe(0);
    for (let i = 0; i < 50; i += 1) say("x");
    expect(floods()).toBe(1);
  });
});
