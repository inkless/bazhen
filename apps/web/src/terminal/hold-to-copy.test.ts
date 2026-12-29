// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cellAt, holdToCopy } from "./hold-to-copy.ts";
import { AFTER_LIFT_MS, HOLD_MS } from "./hold-to-paste.ts";

const COMPATIBLE = ["mousemove", "mousedown", "mouseup", "click", "contextmenu"];
const TOUCHES = ["touchstart", "touchmove", "touchend", "touchcancel"];

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

/** A terminal on a touch device, unless `wanted` says otherwise, whose text is there if `hasText`. */
function terminal({ wanted = true, isGliding = false, hasText = true } = {}) {
  const host = document.createElement("div");
  const screen = host.appendChild(document.createElement("div"));
  const input = screen.appendChild(document.createElement("textarea"));
  const scrollbar = screen.appendChild(document.createElement("div"));
  scrollbar.className = "scrollbar";
  /** What the terminal hears. */
  const heard: string[] = [];
  for (const type of [...TOUCHES, ...COMPATIBLE]) {
    screen.addEventListener(type, () => heard.push(type));
  }
  const held: number[] = [];
  const hold = holdToCopy(host, input, {
    isGliding: () => isGliding,
    held({ clientY }) {
      held.push(clientY);
      return hasText;
    },
  });
  hold.want(wanted);
  let now = 0;
  const wait = (ms: number) => {
    now += ms;
    vi.advanceTimersByTime(ms);
  };
  /** An event as a browser sends it now, with a finger at each of `at`, px down the page. */
  const send = (type: string, at: readonly number[] = [], on: Element = screen) => {
    const sent = new Event(type, { bubbles: true, cancelable: true });
    Object.defineProperties(sent, {
      timeStamp: { value: now },
      touches: { value: at.map((clientY) => ({ clientX: 0, clientY })) },
    });
    on.dispatchEvent(sent);
    return sent;
  };
  return { input, scrollbar, heard, held, hold, wait, send };
}

describe("a finger that rests on the terminal", () => {
  it("is told of once it has rested long enough, where it came down", () => {
    const { held, wait, send } = terminal();
    send("touchstart", [100]);
    send("touchmove", [108]);
    wait(HOLD_MS - 1);
    const before = [...held];
    wait(1);
    expect([before, held]).toEqual([[], [100]]);
  });

  it("isn't once it has moved as far as a swipe, though it comes back", () => {
    const { held, wait, send } = terminal();
    send("touchstart", [100]);
    send("touchmove", [110]);
    send("touchmove", [100]);
    wait(HOLD_MS);
    expect(held).toEqual([]);
  });

  it.each(["touchend", "touchcancel"])("isn't once a %s ended it", (ended) => {
    const { held, wait, send } = terminal();
    send("touchstart", [100]);
    send(ended);
    wait(HOLD_MS);
    expect(held).toEqual([]);
  });

  it("isn't with a second finger", () => {
    const { held, wait, send } = terminal();
    send("touchstart", [100]);
    send("touchstart", [100, 200]);
    wait(HOLD_MS);
    expect(held).toEqual([]);
  });

  it("isn't on the cursor's line, where it pastes, nor on the scrollbar", () => {
    const { held, input, scrollbar, wait, send } = terminal();
    for (const on of [input, scrollbar]) {
      send("touchstart", [100], on);
      wait(HOLD_MS);
      send("touchend", [], on);
    }
    expect(held).toEqual([]);
  });

  it("isn't when it came down to stop a glide", () => {
    const { held, wait, send } = terminal({ isGliding: true });
    send("touchstart", [100]);
    wait(HOLD_MS);
    expect(held).toEqual([]);
  });

  it("isn't on a device with only a mouse, or once the terminal has closed under it", () => {
    const [mouse, closed] = [terminal({ wanted: false }), terminal()];
    for (const { send } of [mouse, closed]) send("touchstart", [100]);
    closed.hold.detach();
    for (const { wait } of [mouse, closed]) wait(HOLD_MS);
    expect([mouse.held, closed.held]).toEqual([[], []]);
  });

  it("is told of once, as soon as the phone says it is a long press", () => {
    const { held, wait, send } = terminal();
    send("touchstart", [100]);
    wait(HOLD_MS - 100);
    const menu = send("contextmenu");
    wait(HOLD_MS);
    expect([held, menu.defaultPrevented]).toEqual([[100], true]);
  });
});

describe("what the terminal hears of a finger", () => {
  it("is all of a tap and of a swipe", () => {
    const { heard, wait, send } = terminal();
    send("touchstart", [100]);
    send("touchmove", [140]);
    wait(HOLD_MS);
    const end = send("touchend");
    for (const type of COMPATIBLE) send(type);
    expect(heard).toEqual(["touchstart", "touchmove", "touchend", ...COMPATIBLE]);
    expect(end.defaultPrevented).toBe(false);
  });

  it("is nothing more once it has been held, and the browser makes no tap of it", () => {
    const { heard, wait, send } = terminal();
    send("touchstart", [100]);
    wait(HOLD_MS);
    const sent = [send("touchmove", [200]), send("touchend")];
    wait(AFTER_LIFT_MS - 1);
    for (const type of COMPATIBLE) sent.push(send(type));
    expect(heard).toEqual(["touchstart"]);
    expect(sent.map((event) => event.defaultPrevented)).toEqual(sent.map(() => true));
  });

  it("is nothing until the last finger lifts, where a second joined the one held", () => {
    const { heard, wait, send } = terminal();
    send("touchstart", [100]);
    wait(HOLD_MS);
    send("touchstart", [100, 200]);
    send("touchmove", [100, 260]);
    send("touchend", [260]);
    send("touchmove", [300]);
    send("touchend");
    expect(heard).toEqual(["touchstart"]);
  });

  it("is all of the next tap, however soon, and of a mouse used later", () => {
    const { heard, wait, send } = terminal();
    send("touchstart", [100]);
    wait(HOLD_MS);
    send("touchend");
    wait(AFTER_LIFT_MS);
    send("mousedown");
    send("touchstart", [100]);
    wait(HOLD_MS);
    send("touchend");
    send("touchstart", [100]);
    send("touchend");
    send("mousedown");
    expect(heard).toEqual([
      "touchstart",
      "mousedown",
      "touchstart",
      "touchstart",
      "touchend",
      "mousedown",
    ]);
  });

  it("is all of a hold where there is no text to show", () => {
    const { heard, wait, send } = terminal({ hasText: false });
    send("touchstart", [100]);
    wait(HOLD_MS);
    send("touchend");
    send("mousedown");
    expect(heard).toEqual(["touchstart", "touchend", "mousedown"]);
  });
});

describe("the cell at a point", () => {
  const box = { left: 10, top: 20, width: 100, height: 80 };
  const at = (clientX: number, clientY: number) =>
    cellAt({ clientX, clientY }, box, { cols: 10, rows: 4, top: 50 });

  it("is counted from the first row on the screen", () => {
    expect([at(10, 20), at(34, 65), at(109, 99)]).toEqual([
      { x: 0, y: 50 },
      { x: 2, y: 52 },
      { x: 9, y: 53 },
    ]);
  });

  it("is the nearest for a point on the terminal's edge, and none for one further off", () => {
    expect([at(4, 14), at(116, 106), at(1, 30), at(30, 109)]).toEqual([
      { x: 0, y: 50 },
      { x: 9, y: 53 },
      null,
      null,
    ]);
  });
});
