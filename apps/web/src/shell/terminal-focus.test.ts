// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { navigate, navigateFromHere } from "./router.tsx";
import { focusTerminal, followPresses, inputOf } from "./terminal-focus.ts";

let stop = () => {};
beforeEach(() => {
  stop = followPresses();
});
afterEach(() => {
  stop();
  vi.useRealTimers();
  vi.restoreAllMocks();
  document.body.replaceChildren();
  window.history.replaceState(null, "", "/");
});

/** Draws the terminal `id` in a pane of `of`'s own, and gives its input. */
function draw(id: string, of?: { agent: string }) {
  const host = document.createElement("div");
  host.className = "terminal-host";
  host.dataset["terminalId"] = id;
  const input = host.appendChild(document.createElement("textarea"));
  input.className = "xterm-helper-textarea";
  if (of === undefined) document.body.append(host);
  else {
    const room = document.createElement("div");
    room.className = "agent-room";
    room.dataset["agent"] = of.agent;
    const pane = room.appendChild(document.createElement("div"));
    pane.className = "docked-room-main";
    pane.append(host);
    document.body.append(room);
  }
  return input;
}

/** Lets the page's observers hear of what was drawn. */
const told = () => new Promise<void>((resolve) => void setTimeout(resolve));

const key = (type: string, code: string, more: KeyboardEventInit = {}) =>
  new KeyboardEvent(type, { code, key: code, bubbles: true, cancelable: true, ...more });

const point = (pointerType: string) =>
  window.dispatchEvent(new PointerEvent("pointerdown", { pointerType }));

const isIn = (input: HTMLElement) => document.activeElement === input;

describe("focusTerminal", () => {
  it("focuses the terminal asked for once it is drawn, not another drawn before it", async () => {
    focusTerminal(() => inputOf("two"));
    const one = draw("one");
    await told();
    const early = isIn(one);
    const two = draw("two");
    await told();
    expect([early, isIn(two)]).toEqual([false, true]);
  });

  it.each([
    ["a key", () => window.dispatchEvent(key("keydown", "KeyA")), false],
    ["a click", () => point("mouse"), false],
    ["a move to another page", () => navigate({ name: "tasks" }), false],
    [
      "a repeat of a held key",
      () => window.dispatchEvent(key("keydown", "Enter", { repeat: true })),
      true,
    ],
  ])("before it is drawn, after %s", async (_, act, focused) => {
    focusTerminal(() => inputOf("one"));
    act();
    const input = draw("one");
    await told();
    expect(isIn(input)).toBe(focused);
  });

  it("gives up on a terminal not drawn within ten seconds", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    focusTerminal(() => inputOf("one"));
    vi.advanceTimersByTime(10_000);
    vi.useRealTimers();
    const input = draw("one");
    await told();
    expect(isIn(input)).toBe(false);
  });

  it("waits for a dialog over the page to close", async () => {
    const root = document.body.appendChild(document.createElement("div"));
    root.id = "root";
    root.setAttribute("aria-hidden", "true");
    const input = draw("one");
    focusTerminal(() => inputOf("one"));
    const under = isIn(input);
    root.removeAttribute("aria-hidden");
    await told();
    expect([under, isIn(input)]).toEqual([false, true]);
  });

  it.each([
    ["a tap", () => point("touch")],
    ["a key", () => window.dispatchEvent(key("keydown", "ArrowDown", { metaKey: true }))],
  ])("focuses it after %s on an iPad", (_, act) => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Macintosh; Intel Mac OS X 10_15_7");
    vi.spyOn(navigator, "maxTouchPoints", "get").mockReturnValue(5);
    const input = draw("one");
    act();
    focusTerminal(() => input);
    expect(isIn(input)).toBe(true);
  });
});

/** The keys the terminal is sent, of those pressed after Enter opened it. */
function sentAfterEnter(...events: KeyboardEvent[]) {
  const input = draw("one");
  const sent: string[] = [];
  for (const type of ["keydown", "keypress"]) {
    input.addEventListener(type, (e) => {
      if (e instanceof KeyboardEvent) sent.push(`${type} ${e.code}`);
    });
  }
  document.body.dispatchEvent(key("keydown", "Enter"));
  focusTerminal(() => input);
  for (const event of events) input.dispatchEvent(event);
  return sent;
}

describe("followPresses", () => {
  it("keeps the key that opened a terminal from it, its keypress and its repeats", () => {
    const repeat = () => key("keydown", "Enter", { repeat: true });
    expect(sentAfterEnter(key("keypress", "Enter"), repeat(), repeat())).toEqual([]);
  });

  it("lets it through once pressed anew, though no keyup came", () => {
    const anew = [key("keydown", "Enter"), key("keypress", "Enter")];
    expect(sentAfterEnter(...anew)).toEqual(["keydown Enter", "keypress Enter"]);
  });

  it("lets another key through meanwhile", () => {
    expect(sentAfterEnter(key("keydown", "KeyA"))).toEqual(["keydown KeyA"]);
  });
});

/** The keys `input` is told are down, as they come. */
function keysTold(input: HTMLElement) {
  const sent: string[] = [];
  input.addEventListener("keydown", ({ code }) => sent.push(code));
  return sent;
}

describe("followPresses, of a key held where no focus is asked for", () => {
  const ENTER = "Enter";

  it("keeps a key pressed outside from a terminal focus goes back to, until it is let go", () => {
    const input = draw("one");
    const sent = keysTold(input);
    document.body.dispatchEvent(key("keydown", ENTER));
    input.focus();
    input.dispatchEvent(key("keydown", ENTER, { repeat: true }));
    const whileHeld = [...sent];
    input.dispatchEvent(key("keyup", ENTER));
    input.dispatchEvent(key("keydown", ENTER));
    input.dispatchEvent(key("keydown", ENTER, { repeat: true }));
    expect([whileHeld, sent]).toEqual([[], [ENTER, ENTER]]);
  });

  it("lets a key held in a terminal go on in it", () => {
    const input = draw("one");
    const sent = keysTold(input);
    input.focus();
    input.dispatchEvent(key("keydown", "KeyA"));
    input.dispatchEvent(key("keydown", "KeyA", { repeat: true }));
    expect(sent).toEqual(["KeyA", "KeyA"]);
  });

  it("keeps every key down as focus is asked for, not only the last pressed", () => {
    const one = draw("one");
    const two = draw("two");
    const sent = keysTold(two);
    one.focus();
    one.dispatchEvent(key("keydown", "ArrowDown"));
    one.dispatchEvent(key("keydown", "ShiftLeft"));
    one.dispatchEvent(key("keydown", "ArrowDown", { repeat: true }));
    focusTerminal(() => two);
    two.dispatchEvent(key("keyup", "ShiftLeft"));
    two.dispatchEvent(key("keydown", "ArrowDown", { repeat: true }));
    expect([isIn(two), sent]).toEqual([true, []]);
  });
});

describe("navigate", () => {
  const agent = { name: "agent", id: "a" } as const;

  it("focuses an agent's own terminal, not its shell's, on the page already or not", () => {
    draw("shell");
    const own = draw("own", { agent: "a" });
    navigate(agent);
    const opened = isIn(own);
    own.blur();
    navigate(agent);
    expect([opened, isIn(own)]).toEqual([true, true]);
  });

  it("still focuses a terminal drawn after a file has opened beside it, but none of a page left", async () => {
    const opened = [];
    for (const path of ["/agents/a/files/x.md", "/tasks"]) {
      document.body.replaceChildren();
      navigate(agent);
      window.history.replaceState(null, "", path);
      window.dispatchEvent(new PopStateEvent("popstate"));
      const own = draw("own", { agent: "a" });
      await told();
      opened.push(isIn(own));
    }
    expect(opened).toEqual([true, false]);
  });

  it("takes no focus when it replaces, nor when the browser goes back", () => {
    const own = draw("own", { agent: "a" });
    navigate(agent, { replace: true });
    const replaced = isIn(own);
    window.dispatchEvent(new PopStateEvent("popstate"));
    expect([replaced, isIn(own)]).toEqual([false, false]);
  });

  it("opens what was awaited, without focus once the person has pressed something", () => {
    const own = draw("own", { agent: "a" });
    const go = navigateFromHere();
    window.dispatchEvent(key("keydown", "KeyA"));
    go(agent);
    expect([window.location.pathname, isIn(own)]).toEqual(["/agents/a", false]);
  });
});
