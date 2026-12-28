import { describe, expect, it } from "vitest";
import {
  LAST_RETRY_MS,
  OFTEN_FOR_MS,
  OFTEN_MS,
  RETRY_JITTER_MS,
  SEEN_FOR_MS,
  SEEN_MS,
  createRetry,
} from "./retry.ts";

const never = () => 0;

/** The waits of the first `count` tries that each fail at once, and when each wait began. */
function waits(retry: ReturnType<typeof createRetry>, count: number, seen: boolean) {
  let now = 5_000;
  return Array.from({ length: count }, () => {
    retry.began(now);
    const wait = retry.wait(now, seen);
    const from = now - 5_000;
    now += wait;
    return { from, wait };
  });
}

const lengths = (all: { wait: number }[]) => all.map(({ wait }) => wait);

/** Each length of the waits that began in the time `from` to `to`. */
const within = (all: ReturnType<typeof waits>, from: number, to: number) =>
  new Set(lengths(all.filter((one) => one.from >= from && one.from < to)));

describe("the waits between a connection's tries", () => {
  it("are of a second for the first half minute, then of a few for minutes, and only then grow", () => {
    const all = waits(createRetry(500, never), 110, true);
    expect([
      within(all, 1, OFTEN_FOR_MS),
      within(all, OFTEN_FOR_MS + OFTEN_MS * 2, SEEN_FOR_MS),
      lengths(all).slice(-1),
    ]).toEqual([new Set([OFTEN_MS]), new Set([SEEN_MS]), [LAST_RETRY_MS]]);
  });

  it("are no longer where the clock was set back during a try", () => {
    const retry = createRetry(500, never);
    retry.began(700_000);
    expect(retry.wait(100_000, true)).toBe(500);
  });

  it("double from the first where nobody looks", () => {
    expect(lengths(waits(createRetry(500, never), 8, false))).toEqual([
      500,
      1_000,
      2_000,
      4_000,
      8_000,
      16_000,
      LAST_RETRY_MS,
      LAST_RETRY_MS,
    ]);
  });

  it("are each a little longer by chance, which the next ones don't grow by", () => {
    const half = RETRY_JITTER_MS / 2;
    const retry = createRetry(500, () => 0.5);
    expect(lengths(waits(retry, 3, false))).toEqual([500 + half, 1_000 + half, 2_000 + half]);
  });

  it("are shorter by the time the try itself took, as one that got no answer", () => {
    const retry = createRetry(500, never);
    waits(retry, 3, true);
    retry.began(10_000);
    const some = retry.wait(10_400, true);
    retry.began(20_000);
    expect([some, retry.wait(24_000, true)]).toEqual([OFTEN_MS - 400, 0]);
  });

  it("are of a second again once a try opened, however long that lasted", () => {
    const retry = createRetry(500, never);
    waits(retry, 60, true);
    retry.began(500_000);
    retry.opened();
    expect(retry.wait(900_000, true)).toBe(OFTEN_MS);
  });

  it("start over once reset", () => {
    const retry = createRetry(250, never);
    waits(retry, 40, true);
    retry.reset();
    expect(lengths(waits(retry, 4, true))).toEqual([250, 500, 1_000, 1_000]);
  });
});
