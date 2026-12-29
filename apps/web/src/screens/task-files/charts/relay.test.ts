import { describe, expect, it } from "vitest";
import { type Ask, MOST_PICTURE, READY } from "./drawing-says.ts";
import { BROKEN, type Told, relay } from "./relay.ts";

const ask = (id: number): Ask => ({ id, text: "pie", light: {}, dark: {}, room: null });
const large = (id: number) => ({ is: "too-large", id });
const MOST = 2 * MOST_PICTURE + 1_000;
const nobody = () => {};

/** A relay with its worker, whose messages the test writes: all that the app and the worker hear. */
function framed() {
  const app: unknown[] = [];
  const worker: (Ask | "ended")[] = [];
  let tell: (told: Told) => void = nobody;
  let says: (said: unknown) => void = nobody;
  let fails: () => void = nobody;
  relay(
    { hear: (heard) => (tell = heard), say: (said) => app.push(said) },
    (_library, heard, failed) => {
      says = heard;
      fails = failed;
      return { ask: (one) => worker.push(one), end: () => worker.push("ended") };
    },
  );
  tell({ library: "x" });
  return {
    app,
    worker,
    tell: (told: Told) => tell(told),
    says: (said: unknown) => says(said),
    fails: () => fails(),
  };
}

/** One whose worker is up and has been asked for the chart 1. */
function waiting() {
  const frame = framed();
  frame.says(READY);
  frame.tell(ask(1));
  return frame;
}

describe("the relay", () => {
  it("passes on that the worker is up, and its answer to each chart", () => {
    const frame = waiting();
    frame.says(large(1));
    frame.tell(ask(2));
    frame.says(large(2));
    expect(frame.app).toEqual([READY, large(1), large(2)]);
    expect(frame.worker).toEqual([ask(1), ask(2)]);
  });

  it.each<[string, unknown]>([
    ["another chart's answer", large(2)],
    ["no answer at all", "hello"],
    ["nothing", null],
    ["that it is up again", READY],
    ["an answer with more within it", { ...large(1), more: { deep: 1 } }],
    ["an answer with a number without end", { ...large(1), more: 10n ** 5_000n }],
    ["an answer longer than two pictures", { ...large(1), light: "x".repeat(MOST) }],
    ["an answer with a name as long", { ...large(1), ["x".repeat(MOST)]: 1 }],
    [
      "an answer of too many parts",
      { ...large(1), ...Object.fromEntries(Array.from({ length: MOST / 5 }, (_, i) => [i, 1])) },
    ],
  ])("ends the worker at %s, and says only that", (_, said) => {
    const frame = waiting();
    frame.says(said);
    expect([frame.app, frame.worker]).toEqual([
      [READY, BROKEN],
      [ask(1), "ended"],
    ]);
  });

  it("ends a worker that goes on after its answer, and passes on nothing more of it", () => {
    const frame = waiting();
    for (let i = 0; i < 1000; i += 1) frame.says(large(1));
    expect([frame.app, frame.worker]).toEqual([
      [READY, large(1), BROKEN],
      [ask(1), "ended"],
    ]);
  });

  it("believes nothing of a worker it has ended, be it the answer that was awaited", () => {
    const frame = waiting();
    frame.fails();
    frame.says(large(1));
    frame.fails();
    expect(frame.app).toEqual([READY, BROKEN]);
  });

  it("ends a worker that says anything before it is up", () => {
    const frame = framed();
    frame.says(large(1));
    expect([frame.app, frame.worker]).toEqual([[BROKEN], ["ended"]]);
  });

  it("ends a worker that fails", () => {
    const frame = framed();
    frame.fails();
    expect([frame.app, frame.worker]).toEqual([[BROKEN], ["ended"]]);
  });
});
