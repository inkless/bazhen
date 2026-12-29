// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { historyOf } from "./steps.fixture.ts";
import { step } from "./steps.ts";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

/** What the browser's own history was asked for, which knows of pages before the app's. */
const own = () => vi.spyOn(window.history, "go").mockImplementation(() => undefined);
const asDesktop = () =>
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("X11; Linux Chrome/1 Electron/1");

/** Waits until the steps on their way have ended. */
const ended = () => new Promise((done) => setTimeout(done));

describe("step", () => {
  it("goes to the page before or after among the app's own, past what a frame did", async () => {
    const { went } = historyOf(1, 3);
    const go = own();
    for (const by of [-1, 1, 1] as const) {
      step(by);
      await ended();
    }
    expect([went, go.mock.calls]).toEqual([[0, 1, 2], []]);
  });

  it("goes one further for each press while a step is on its way, and no further than there is", async () => {
    asDesktop();
    const { went } = historyOf(3, 4);
    for (let n = 0; n < 5; n += 1) step(-1);
    await ended();
    step(1);
    await ended();
    expect(went).toEqual([2, 1, 0, 1]);
  });

  it("goes on to what was before the app in a tab, and nowhere in the desktop window", () => {
    const { went } = historyOf(0, 1);
    const go = own();
    step(-1);
    asDesktop();
    step(-1);
    step(1);
    expect([went, go.mock.calls]).toEqual([[], [[-1]]]);
  });

  it("asks the browser's history where a browser tells of no pages", () => {
    const go = own();
    step(-1);
    step(1);
    expect(go.mock.calls).toEqual([[-1], [1]]);
  });

  it("starts from the page there is after a step that came to nothing", async () => {
    const come = vi.fn<() => Promise<void>>(() => Promise.resolve());
    come.mockRejectedValueOnce(new Error("interrupted"));
    const { went } = historyOf(2, 3, come);
    step(-1);
    await ended();
    step(-1);
    await ended();
    expect(went).toEqual([1, 1]);
  });
});
