import { describe, expect, it } from "vitest";
import { leavingBy } from "./leaving.ts";

/** A history whose steps the frame and the page add to, and what a step back in it does. */
function historyOf(length: number, back: () => void = () => undefined) {
  let backs = 0;
  return {
    length,
    back() {
      backs += 1;
      back();
    },
    backs: () => backs,
  };
}

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

/** Goes on from a frame that loaded once, and again after the click, as `blocked` leaves the history. */
function clicked(
  watch: ReturnType<typeof leavingBy>,
  history: { length: number },
  blocked: number,
): { went: () => number; onLoad: () => void } {
  const leaving = watch();
  let count = 0;
  leaving.onLoad();
  history.length = blocked;
  leaving.onLoad();
  leaving.leave(() => (count += 1));
  return { went: () => count, onLoad: leaving.onLoad };
}

describe("leaving a frame", () => {
  it("goes on at once where the browser added no step", () => {
    const history = historyOf(3);
    expect(clicked(leavingBy(history), history, 3).went()).toBe(1);
    expect(history.backs()).toBe(0);
  });

  it("goes on after a moment where the frame isn't loaded again, whatever the length says of a jump", async () => {
    const history = historyOf(3);
    const leaving = leavingBy(history)();
    let went = 0;
    leaving.onLoad();
    history.length = 4;
    leaving.leave(() => (went += 1));
    await wait(200);
    expect([went, history.backs()]).toEqual([1, 0]);
  });

  it("waits for the frame to load again where the browser tells of the block first", () => {
    const history = historyOf(3);
    const leaving = leavingBy(history)();
    let went = 0;
    leaving.onLoad();
    leaving.leave(() => (went += 1));
    history.length = 4;
    leaving.onLoad();
    expect([history.backs(), went]).toEqual([1, 0]);
    leaving.onLoad();
    expect(went).toBe(1);
  });

  it("takes back the step the browser added, and goes on once the frame is as it was", () => {
    const history = historyOf(3);
    const { went, onLoad } = clicked(leavingBy(history), history, 4);
    expect([history.backs(), went()]).toEqual([1, 0]);
    onLoad();
    expect(went()).toBe(1);
  });

  it("knows a browser that added one, where the length can't tell", () => {
    const history = historyOf(3);
    const watch = leavingBy(history);
    clicked(watch, history, 4).onLoad();
    const { went, onLoad } = clicked(watch, history, 4);
    expect([history.backs(), went()]).toEqual([2, 0]);
    onLoad();
    expect(went()).toBe(1);
  });

  it("goes on without the frame's answer after a moment, and learns nothing from it", async () => {
    const history = historyOf(3);
    const watch = leavingBy(history);
    const { went } = clicked(watch, history, 4);
    await wait(400);
    expect(went()).toBe(1);
    clicked(watch, history, 4);
    expect(history.backs()).toBe(1);
  });

  it("takes no step of the app's own for the browser's", () => {
    const history = historyOf(3);
    const leaving = leavingBy(history)();
    let went = 0;
    leaving.onLoad();
    history.length = 4;
    leaving.onMove();
    leaving.onLoad();
    leaving.leave(() => (went += 1));
    expect([history.backs(), went]).toEqual([0, 1]);
  });

  it("goes nowhere once the person has gone elsewhere, and only once however often it is asked", async () => {
    const history = historyOf(3);
    const leaving = leavingBy(history)();
    const went: string[] = [];
    leaving.onLoad();
    history.length = 4;
    leaving.onLoad();
    leaving.leave(() => went.push("first"));
    leaving.leave(() => went.push("second"));
    expect(history.backs()).toBe(1);
    leaving.stop();
    await wait(400);
    expect(went).toEqual([]);
  });
});
