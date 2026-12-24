// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { AFTER_LIFT_MS, HOLD_MS, holdToPaste } from "./hold-to-paste.ts";

const COMPATIBLE = ["mousemove", "mousedown", "mouseup", "click", "contextmenu"];

/** An event as a browser sends it `at` ms, with `fingers` still down, `y` px down the page. */
function event(type: string, at: number, fingers = 0, y = 0): Event {
  const made = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperties(made, {
    timeStamp: { value: at },
    touches: { value: Array.from({ length: fingers }, () => ({ clientX: 0, clientY: y })) },
  });
  return made;
}

/** A terminal on a touch device, unless `wanted` says otherwise, and what its program would get. */
function terminal({ wanted = true } = {}) {
  const host = document.createElement("div");
  const screen = host.appendChild(document.createElement("div"));
  const input = screen.appendChild(document.createElement("textarea"));
  const got: string[] = [];
  for (const type of COMPATIBLE) screen.addEventListener(type, () => got.push(type));
  const moves: Event[] = [];
  screen.addEventListener("touchmove", (move) => moves.push(move));
  const placed: string[] = [];
  const hold = holdToPaste(host, input, () => placed.push("on the cursor"));
  hold.want(wanted);
  const send = (
    type: string,
    at: number,
    { fingers = 0, on = input, y = 0 }: { fingers?: number; on?: Element; y?: number } = {},
  ) => {
    const sent = event(type, at, fingers, y);
    on.dispatchEvent(sent);
    return sent;
  };
  /** A finger on `on` from 0 to `ms`, and the mouse events a browser may send for it. */
  const touch = (ms: number, on: Element = input) => {
    send("touchstart", 0, { fingers: 1, on });
    send("touchend", ms, { on });
    for (const type of COMPATIBLE) send(type, ms + 10, { on });
  };
  return { host, screen, input, got, moves, placed, hold, send, touch };
}

const isOn = (host: HTMLElement) => host.hasAttribute("data-holds-paste");

describe("where the input lies on the cursor's line", () => {
  it("does on a touch device, and not on one with only a mouse", () => {
    const [touch, mouse] = [terminal(), terminal({ wanted: false })];
    expect([isOn(touch.host), isOn(mouse.host)]).toEqual([true, false]);
  });

  it("doesn't while the view is scrolled back, and does again at the bottom", () => {
    const { host, hold } = terminal();
    hold.following(false);
    const back = isOn(host);
    hold.following(true);
    expect([back, isOn(host)]).toEqual([false, true]);
  });

  it("doesn't come with the bottom of the output on a device with only a mouse", () => {
    const { host, hold } = terminal({ wanted: false });
    hold.following(false);
    hold.following(true);
    expect(isOn(host)).toBe(false);
  });
});

describe("the mouse events a browser sends for a touch on the line", () => {
  it("reach the program after a tap", () => {
    const { got, touch } = terminal();
    touch(HOLD_MS - 100);
    expect(got).toEqual(COMPATIBLE);
  });

  it("don't after a hold", () => {
    const { got, touch } = terminal();
    touch(HOLD_MS);
    expect(got).toEqual([]);
  });

  it("don't while the finger is down, though the phone's menu may open", () => {
    const { got, send } = terminal();
    send("touchstart", 0, { fingers: 1 });
    send("mousemove", 400);
    const menu = send("contextmenu", 400);
    expect([got, menu.defaultPrevented]).toEqual([[], false]);
  });

  it("don't once the phone has taken the touch for its menu, however soon", () => {
    const { got, send } = terminal();
    send("touchstart", 0, { fingers: 1 });
    send("touchcancel", 300);
    send("mousedown", 310);
    expect(got).toEqual([]);
  });

  it("reach it for a tap soon after a hold", () => {
    const { got, send, touch } = terminal();
    touch(HOLD_MS);
    send("touchstart", HOLD_MS + 100, { fingers: 1 });
    send("touchend", HOLD_MS + 150);
    send("mousedown", HOLD_MS + 160);
    expect(got).toEqual(["mousedown"]);
  });

  it("reach it from a mouse used after a hold", () => {
    const { got, send, touch } = terminal();
    touch(HOLD_MS);
    send("mousedown", HOLD_MS + AFTER_LIFT_MS + 1);
    expect(got).toEqual(["mousedown"]);
  });

  it("reach it after a hold elsewhere in the terminal", () => {
    const { got, screen, touch } = terminal();
    touch(HOLD_MS, screen);
    expect(got).toEqual(COMPATIBLE);
  });

  it("reach it after a hold on a device with only a mouse", () => {
    const { got, touch } = terminal({ wanted: false });
    touch(HOLD_MS);
    expect(got).toEqual(COMPATIBLE);
  });

  it("reach it after a hold once the terminal has closed", () => {
    const { got, hold, touch } = terminal();
    hold.detach();
    touch(HOLD_MS);
    expect(got).toEqual(COMPATIBLE);
  });
});

describe("text left in the input", () => {
  it("goes as a finger comes down on it, so the phone has none to select", () => {
    const { input, send } = terminal();
    input.value = "typed before";
    send("touchstart", 0, { fingers: 1 });
    expect(input.value).toBe("");
  });

  it("stays while a word is composed, and goes at a touch after it", () => {
    const { input, send } = terminal();
    input.value = "ni hao";
    send("compositionstart", 0);
    send("touchstart", 10, { fingers: 1 });
    const composing = input.value;
    send("compositionend", 20);
    send("touchstart", 30, { fingers: 1 });
    expect([composing, input.value]).toEqual(["ni hao", ""]);
  });
});

describe("a finger that moves on the line", () => {
  it("is nobody's swipe until it has gone further than one that only rests does", () => {
    const { moves, send } = terminal();
    send("touchstart", 0, { fingers: 1, y: 100 });
    for (const y of [103, 91]) send("touchmove", 100, { fingers: 1, y });
    const resting = moves.length;
    for (const y of [110, 103]) send("touchmove", 200, { fingers: 1, y });
    expect([resting, moves.length]).toEqual([0, 2]);
  });

  it("swipes from the first when it began elsewhere, or with a second finger", () => {
    const { moves, screen, send } = terminal();
    send("touchstart", 0, { fingers: 1, on: screen });
    send("touchmove", 10, { fingers: 1, on: screen, y: 1 });
    send("touchstart", 20, { fingers: 2 });
    send("touchmove", 30, { fingers: 2, y: 1 });
    expect(moves.length).toBe(2);
  });
});

const nextTurn = () => new Promise((done) => setTimeout(done));

describe("where xterm.js leaves the input", () => {
  it("is the cursor's line again once a menu has opened elsewhere", async () => {
    const { placed, screen, send } = terminal();
    send("contextmenu", 0, { on: screen });
    const atOnce = [...placed];
    await nextTurn();
    expect([atOnce, placed]).toEqual([[], ["on the cursor"]]);
  });

  it("isn't touched on a device with only a mouse, or once the terminal has closed", async () => {
    const [mouse, closed] = [terminal({ wanted: false }), terminal()];
    mouse.send("contextmenu", 0, { on: mouse.screen });
    closed.send("contextmenu", 0, { on: closed.screen });
    closed.hold.detach();
    await nextTurn();
    expect([mouse.placed, closed.placed]).toEqual([[], []]);
  });

  it("has a composed word start at the cursor, where a keyboard shows its choices", () => {
    const { input, send } = terminal();
    input.style.left = "120px";
    send("compositionstart", 0);
    const composing = input.style.textIndent;
    send("compositionend", 10);
    expect([composing, input.style.textIndent]).toEqual(["120px", ""]);
  });
});
