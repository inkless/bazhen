import { describe, expect, it } from "vitest";
import { FOCUS_OUT, trackPresence } from "./presence.ts";

/** A terminal that drives, on a page in the front, whose program asked for focus reports. */
function terminal(focused: boolean) {
  const focus = { held: focused };
  const sent: string[] = [];
  let shown = true;
  const show = (now: boolean) => {
    if (now === shown) return;
    if (!now) presence.hiding();
    shown = now;
    sent.push(now ? "shown" : "hidden");
  };
  const stream = {
    report: (bytes: Uint8Array) => sent.push(new TextDecoder().decode(bytes)) > 0,
    show,
  };
  const presence = trackPresence(
    () => stream,
    () => true,
    () => focus.held,
  );
  return {
    presence,
    /** Takes the terminal off the page, and its focus with it, as the browser does. */
    leave: () => {
      presence.shown(false);
      focus.held = false;
    },
    hidePage: () => show(false),
    /** What the stream was given, once this turn is over. */
    sent: () => Promise.resolve().then(() => sent),
  };
}

describe("a terminal leaving the page", () => {
  it("tells its program once that focus is lost, before it says it is hidden", async () => {
    const view = terminal(true);
    view.leave();
    expect(await view.sent()).toEqual([FOCUS_OUT, "hidden"]);
  });

  it("says nothing of focus again after the blur said it", async () => {
    const view = terminal(true);
    view.leave();
    view.presence.report(FOCUS_OUT);
    expect(await view.sent()).toEqual([FOCUS_OUT, "hidden"]);
  });

  it("says nothing of focus it didn't have", async () => {
    const view = terminal(false);
    view.leave();
    expect(await view.sent()).toEqual(["hidden"]);
  });

  it("says nothing if it is back in the same turn", async () => {
    const view = terminal(true);
    view.presence.shown(false);
    view.presence.shown(true);
    expect(await view.sent()).toEqual([]);
  });
});

describe("a terminal whose page goes to the background", () => {
  it("tells its program that focus is lost, before it says it is hidden", async () => {
    const view = terminal(true);
    view.hidePage();
    expect(await view.sent()).toEqual([FOCUS_OUT, "hidden"]);
  });
});
