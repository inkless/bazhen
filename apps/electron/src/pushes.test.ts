import { describe, expect, it } from "vitest";
import { pushes } from "./pushes.ts";

/** A page's pushes, and the clock they go by. */
const at = () => {
  const clock = { ms: 0 };
  return { clock, page: pushes(() => clock.ms) };
};

describe("a page that comes up by itself", () => {
  it("comes up once in ten seconds", () => {
    const { clock, page } = at();
    const first = page.take();
    clock.ms = 9_999;
    const soon = page.take();
    clock.ms = 10_000;
    expect([first, soon, page.take()]).toEqual([true, false, true]);
  });

  it("rests for a minute once it is left within ten seconds", () => {
    const { clock, page } = at();
    page.take();
    clock.ms = 9_999;
    page.left();
    clock.ms = 69_998;
    const resting = page.take();
    clock.ms = 69_999;
    expect([resting, page.take()]).toEqual([false, true]);
  });

  it("may come up again once the person stayed with it for longer", () => {
    const { clock, page } = at();
    page.take();
    clock.ms = 10_000;
    page.left();
    expect(page.take()).toBe(true);
  });

  it("doesn't rest where the person brought it up", () => {
    const { page } = at();
    page.left();
    expect(page.take()).toBe(true);
  });
});
