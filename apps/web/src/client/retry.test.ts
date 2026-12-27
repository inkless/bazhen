import { describe, expect, it } from "vitest";
import { OFTEN_FOR_MS, RETRY_JITTER_MS, createRetry } from "./retry.ts";

const never = () => 0;

/** The first `count` waits of tries that each fail at once, and when the last began. */
function waits(retry: ReturnType<typeof createRetry>, count: number, often: boolean) {
  let now = 5_000;
  return Array.from({ length: count }, () => {
    const wait = retry.wait(now, { often, last: 8_000 });
    now += wait;
    return wait;
  });
}

describe("the waits between a connection's tries", () => {
  it("are of a second for the first half minute, and only then grow", () => {
    const all = waits(createRetry(500, never), 36, true);
    const early = all.slice(0, 31);
    expect([early, early.reduce((a, b) => a + b) >= OFTEN_FOR_MS, all.slice(31)]).toEqual([
      [500, ...Array.from({ length: 30 }, () => 1_000)],
      true,
      [2_000, 4_000, 8_000, 8_000, 8_000],
    ]);
  });

  it("double from the first where nobody waits", () => {
    expect(waits(createRetry(500, never), 6, false)).toEqual([
      500, 1_000, 2_000, 4_000, 8_000, 8_000,
    ]);
  });

  it("are each a little longer by chance, which the next ones don't grow by", () => {
    const half = RETRY_JITTER_MS / 2;
    expect(
      waits(
        createRetry(500, () => 0.5),
        3,
        false,
      ),
    ).toEqual([500 + half, 1_000 + half, 2_000 + half]);
  });

  it("start over once reset", () => {
    const retry = createRetry(250, never);
    waits(retry, 40, true);
    retry.reset();
    expect(waits(retry, 4, true)).toEqual([250, 500, 1_000, 1_000]);
  });
});
