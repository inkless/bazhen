// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { CLICK_SETTLES_MS, FOCUS_SETTLES_MS, giveFocusBack, takeOnFocus } from "./take-on-focus.ts";

/** Timers that run as `advance` reaches them. */
function clock() {
  let now = 0;
  let next = 0;
  const timers = new Map<number, { at: number; run: () => void }>();
  const env = {
    setTimeout: (run: () => void, ms: number) => {
      timers.set(++next, { at: now + ms, run });
      return next;
    },
    clearTimeout: (timer: number) => void timers.delete(timer),
  };
  const advance = (ms: number) => {
    now += ms;
    const due = [...timers].filter(([, { at }]) => at <= now);
    for (const [timer, { run }] of due) {
      timers.delete(timer);
      run();
    }
  };
  return { env, advance };
}

const nothing = () => {};

const mouse = (type: string, on: Element, button = 0) =>
  on.dispatchEvent(new MouseEvent(type, { bubbles: true, button }));

/** An attached terminal on a visible page, without focus, and what a person does with it. */
function terminal({ attached = true } = {}) {
  const { env, advance } = clock();
  const host = document.createElement("div");
  const input = host.appendChild(document.createElement("textarea"));
  const screen = host.appendChild(document.createElement("div"));
  const scrollbar = host.appendChild(document.createElement("div"));
  scrollbar.className = "invisible scrollbar vertical";
  const is = { focused: false, selected: false, visible: true, taken: 0 };
  let onVisibility = nothing;
  /** What waits for the output before it to be drawn, while output is. */
  let waiting: (() => void)[] | null = null;
  const taking = takeOnFocus(
    host,
    input,
    {
      ...env,
      visible: () => is.visible,
      onVisibility: (changed) => {
        onVisibility = changed;
        return () => undefined;
      },
    },
    {
      holdsFocus: () => is.focused,
      hasSelection: () => is.selected,
      inTurn(step) {
        if (waiting === null) step();
        else waiting.push(step);
      },
      take: () => (is.taken += 1),
    },
  );
  if (attached) taking.attached(true);
  const focus = () => {
    if (is.focused) return;
    is.focused = true;
    input.dispatchEvent(new FocusEvent("focus"));
  };
  return {
    is,
    input,
    taking,
    advance,
    focus,
    blur: () => {
      is.focused = false;
      input.dispatchEvent(new FocusEvent("blur"));
    },
    /** Presses a button, which focuses the terminal as xterm.js does. */
    press: (on: Element = screen, button = 0) => {
      mouse("mousedown", on, button);
      focus();
    },
    release: (button = 0) => mouse("mouseup", document.body, button),
    /** The pointer moves over the page, with `buttons` down. */
    move: (buttons = 0) =>
      document.body.dispatchEvent(new MouseEvent("mousemove", { buttons, bubbles: true })),
    menu: () => mouse("contextmenu", screen),
    compose: () => input.dispatchEvent(new CompositionEvent("compositionstart")),
    scrollbar,
    /** Output comes, which is drawn once `drawn` is called. */
    output: () => (waiting = []),
    drawn: () => {
      const steps = waiting ?? [];
      waiting = null;
      for (const step of steps) step();
    },
    visible: (now: boolean) => {
      is.visible = now;
      onVisibility();
    },
  };
}

/** Long enough for anything still to come. */
const LATER_MS = 10 * (FOCUS_SETTLES_MS + CLICK_SETTLES_MS);

describe("focus coming to a terminal", () => {
  it("takes it once focus has stayed a moment, and once only", () => {
    const view = terminal();
    view.focus();
    view.advance(FOCUS_SETTLES_MS - 1);
    const before = view.is.taken;
    view.advance(1);
    view.advance(LATER_MS);
    expect([before, view.is.taken]).toEqual([0, 1]);
  });

  it("doesn't take one given its focus back, and takes it once a person puts focus in it again", () => {
    const { is, input, advance, focus, blur } = terminal();
    document.body.append(input);
    is.focused = true;
    giveFocusBack(input);
    advance(FOCUS_SETTLES_MS);
    const given = [document.activeElement === input, is.taken];
    blur();
    focus();
    advance(FOCUS_SETTLES_MS);
    input.remove();
    expect([given, is.taken]).toEqual([[true, 0], 1]);
  });

  it("doesn't take one that focus only passes through", () => {
    const view = terminal();
    view.focus();
    view.advance(FOCUS_SETTLES_MS - 1);
    view.blur();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it("doesn't take one that leaves the page before then", () => {
    const view = terminal();
    view.focus();
    view.taking.drop();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it("takes one still opening as it attaches, if it has focus still", () => {
    const stays = terminal({ attached: false });
    const leaves = terminal({ attached: false });
    for (const view of [stays, leaves]) {
      view.focus();
      view.advance(LATER_MS);
    }
    leaves.blur();
    const before = [stays.is.taken, leaves.is.taken];
    for (const view of [stays, leaves]) view.taking.attached(true);
    expect([before, [stays.is.taken, leaves.is.taken]]).toEqual([
      [0, 0],
      [1, 0],
    ]);
  });

  it("takes one still opening as it attaches, though its first tries to connect failed", () => {
    const view = terminal({ attached: false });
    view.focus();
    view.taking.attached(false);
    view.advance(LATER_MS);
    view.taking.attached(false);
    const before = view.is.taken;
    view.taking.attached(true);
    expect([before, view.is.taken]).toEqual([0, 1]);
  });

  it("doesn't take one as it reattaches, for focus that came before the connection was lost", () => {
    const waiting = terminal();
    const due = terminal();
    waiting.focus();
    waiting.advance(FOCUS_SETTLES_MS - 1);
    due.output();
    due.focus();
    due.advance(FOCUS_SETTLES_MS);
    for (const view of [waiting, due]) {
      view.taking.attached(false);
      view.drawn();
      view.advance(LATER_MS);
      view.taking.attached(true);
      view.advance(LATER_MS);
    }
    expect([waiting.is.taken, due.is.taken]).toEqual([0, 0]);
  });

  it("doesn't take one as it reattaches, for a click while the connection was lost", () => {
    const view = terminal();
    view.taking.attached(false);
    view.press();
    view.release();
    view.advance(CLICK_SETTLES_MS - 1);
    view.taking.attached(true);
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it("takes one on a click after it reattached", () => {
    const view = terminal();
    view.taking.attached(false);
    view.taking.attached(true);
    view.press();
    view.release();
    view.advance(CLICK_SETTLES_MS);
    expect(view.is.taken).toBe(1);
  });

  it("doesn't take one while text is composed in it, which takes it once committed", () => {
    const view = terminal();
    view.focus();
    view.compose();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it("doesn't take one again as it reattaches", () => {
    const view = terminal();
    view.focus();
    view.advance(LATER_MS);
    view.taking.attached(false);
    view.taking.attached(true);
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(1);
  });

  it("takes one whose page is in front again with focus still in it, and never one behind", () => {
    const view = terminal();
    view.focus();
    view.visible(false);
    view.advance(LATER_MS);
    const behind = view.is.taken;
    view.visible(true);
    view.advance(FOCUS_SETTLES_MS);
    expect([behind, view.is.taken]).toEqual([0, 1]);
  });

  it("doesn't take one given focus on a page behind", () => {
    const view = terminal();
    view.visible(false);
    view.focus();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it.each([
    ["its release", "release"],
    ["the next move, its release lost", "move"],
  ] as const)(
    "takes one that gets focus back while a button is down only once %s says it is up",
    (_, end) => {
      const view = terminal();
      view.press();
      view.blur();
      view.focus();
      view.move(1);
      view.advance(LATER_MS);
      const down = view.is.taken;
      view[end]();
      view.advance(FOCUS_SETTLES_MS);
      const up = view.is.taken;
      view.press(undefined, 2);
      view.release(2);
      view.advance(LATER_MS);
      expect([down, up, view.is.taken]).toEqual([0, 1, 1]);
    },
  );

  it("leaves one alone whose page is in front again without focus in it", () => {
    const view = terminal();
    view.visible(false);
    view.visible(true);
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it("doesn't take one a press comes to while its output is still being drawn", () => {
    const pressed = terminal();
    const left = terminal();
    for (const view of [pressed, left]) {
      view.output();
      view.focus();
      view.advance(FOCUS_SETTLES_MS);
    }
    pressed.press();
    const before = left.is.taken;
    for (const view of [pressed, left]) view.drawn();
    expect([before, pressed.is.taken, left.is.taken]).toEqual([0, 0, 1]);
  });

  it("doesn't take one with text selected, which its new size would clear", () => {
    const view = terminal();
    view.is.selected = true;
    view.focus();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });
});

describe("the mouse in a terminal", () => {
  it("takes it once a click can't become a double click", () => {
    const view = terminal();
    view.press();
    view.release();
    view.advance(CLICK_SETTLES_MS - 1);
    const before = view.is.taken;
    view.advance(1);
    expect([before, view.is.taken]).toEqual([0, 1]);
  });

  it("takes it on a click where focus was already", () => {
    const view = terminal();
    view.focus();
    view.advance(FOCUS_SETTLES_MS);
    view.press();
    view.release();
    view.advance(CLICK_SETTLES_MS);
    expect(view.is.taken).toBe(2);
  });

  it("never takes it while the button is down, though its press gave the window focus first", () => {
    const view = terminal();
    view.focus();
    view.press();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it("doesn't take it when a drag selected text", () => {
    const view = terminal();
    view.press();
    view.is.selected = true;
    view.release();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it("doesn't take it between the clicks of a double click, nor after it", () => {
    const view = terminal();
    view.press();
    view.release();
    view.advance(CLICK_SETTLES_MS - 1);
    view.press();
    view.is.selected = true;
    view.advance(LATER_MS);
    view.release();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it.each([
    ["the right button", { button: 2 }],
    ["the middle button", { button: 1 }],
  ])("doesn't take it on %s", (_, { button }) => {
    const view = terminal();
    view.press(undefined, button);
    view.release(button);
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it("doesn't take it under a menu a click opened, and takes it on the next click", () => {
    const view = terminal();
    view.press();
    view.menu();
    view.release();
    view.advance(LATER_MS);
    const under = view.is.taken;
    view.press();
    view.release();
    view.advance(CLICK_SETTLES_MS);
    expect([under, view.is.taken]).toEqual([0, 1]);
  });

  it.each([
    ["before the release, as on a Mac and Linux", ["menu", "release"]],
    ["after it, as on Windows", ["release", "menu"]],
  ] as const)(
    "takes it after a click its program was kept from, though its menu opens %s",
    (_, order) => {
      const view = terminal();
      const steps = {
        menu: view.menu,
        release: () => {
          view.release(2);
          view.taking.clicked();
        },
      };
      view.press(undefined, 2);
      for (const step of order) steps[step]();
      view.advance(CLICK_SETTLES_MS - 1);
      const before = view.is.taken;
      view.advance(1);
      const after = view.is.taken;
      view.press();
      view.menu();
      view.release();
      view.advance(LATER_MS);
      expect([before, after, view.is.taken]).toEqual([0, 1, 1]);
    },
  );

  it("doesn't take it as focus comes back while the button that opened its menu is down", () => {
    const view = terminal();
    view.press(undefined, 2);
    view.menu();
    view.blur();
    view.focus();
    view.advance(LATER_MS);
    const down = view.is.taken;
    view.release(2);
    view.advance(FOCUS_SETTLES_MS);
    expect([down, view.is.taken]).toEqual([0, 1]);
  });

  it("doesn't take it on a press of its scrollbar", () => {
    const view = terminal();
    view.press(view.scrollbar);
    view.release();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it("doesn't take it after a click whose take was dropped, as a key took it since", () => {
    const view = terminal();
    view.press();
    view.taking.drop();
    view.release();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });

  it("takes nothing once detached", () => {
    const view = terminal();
    view.focus();
    view.taking.detach();
    view.press();
    view.release();
    view.advance(LATER_MS);
    expect(view.is.taken).toBe(0);
  });
});
