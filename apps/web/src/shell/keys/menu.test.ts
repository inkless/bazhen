// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { appKeyHandlers } from "./listen.ts";
import { MENU_EVENT, answerMenu } from "./menu.ts";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

/** Tells the page of `what` as the desktop app does; gives whether the page took it. */
const tell = (what: unknown) =>
  !window.dispatchEvent(new CustomEvent(MENU_EVENT, { cancelable: true, detail: what }));

describe("answerMenu", () => {
  it("does what the page does on the action's key, once the app has its answer, until it is stopped", () => {
    const done: string[] = [];
    const handlers = appKeyHandlers(() => undefined);
    for (const action of ["settings", "page.reload", "config.reload"])
      handlers.register(action, () => done.push(action));
    const stop = answerMenu(window, handlers);
    const took = [tell("config.reload"), tell("page.reload"), tell("settings")];
    const before = [...done];
    vi.runAllTimers();
    stop();
    expect([took, before, done, tell("settings")]).toEqual([
      [true, true, true],
      [],
      ["config.reload", "page.reload", "settings"],
      false,
    ]);
  });

  it("takes nothing that the page can't do now, and no action that isn't in the menu", () => {
    const run = vi.fn<() => void>();
    const handlers = appKeyHandlers(() => undefined);
    handlers.register("shell.close", run);
    const stop = answerMenu(window, handlers);
    const took = [tell("config.reload"), tell("shell.close"), tell(7), tell(undefined)];
    vi.runAllTimers();
    stop();
    expect([took, run.mock.calls]).toEqual([[false, false, false, false], []]);
  });
});
