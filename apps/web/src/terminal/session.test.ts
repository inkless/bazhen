// @vitest-environment happy-dom
import { withoutEventReports } from "@bazhen/protocol/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { StreamEnv } from "../client/terminal-stream.ts";
import { fakeCanvas } from "./canvas.fixture.ts";
import { type Copy, MOST_COPIED_BYTES } from "./clipboard-write.ts";
import { DEFAULT_KEY_MAP } from "./keymap.ts";
import { lastRoomReader } from "./last-room.fixture.ts";
import { COPY_HELD_MS } from "./pending-copy.ts";
import { ROOM_HELD_MS } from "./room.ts";
import { GRID_ARRIVES_MS, NOT_SENT, type SessionEvents, openSession } from "./session.ts";
import { BUILT_IN, type TerminalSettings } from "./settings.ts";
import { CLICK_SETTLES_MS, FOCUS_SETTLES_MS } from "./take-on-focus.ts";
import { base64, fakeStreams } from "./terminal.fixture.ts";
import { KEPT_FOR_MS, giveTyped, keepTyped } from "./typed-early.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const CELL = { width: 10, height: 20 };
/** The strip kept for the scrollbar, a terminal's right edge, in px. */
const SCROLLBAR_PX = 8;
/** The letters xterm.js draws to measure one. */
const MEASURED_LETTERS = 32;

const resized = new Map<Element, () => void>();
beforeEach(() => {
  fakeCanvas();
  // happy-dom lays nothing out, so every letter is measured as CELL.
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(
    CELL.width * MEASURED_LETTERS,
  );
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(CELL.height);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly #wake: () => void;
      constructor(wake: () => void) {
        this.#wake = wake;
      }
      observe(element: Element) {
        resized.set(element, this.#wake);
      }
      disconnect() {}
    },
  );
});
afterEach(() => {
  resized.clear();
  document.body.replaceChildren();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** A box on the page with room for a grid of `cols` by `rows`. */
function box(cols: number, rows: number) {
  const host = document.createElement("div");
  const fit = (c: number, r: number) => {
    const [width, height] = [c * CELL.width + SCROLLBAR_PX, r * CELL.height];
    Object.assign(host.style, { width: `${width}px`, height: `${height}px` });
    Object.defineProperty(host, "clientWidth", { value: width, configurable: true });
    Object.defineProperty(host, "clientHeight", { value: height, configurable: true });
  };
  fit(cols, rows);
  const unpadded = document.createElement("style");
  unpadded.textContent = ".xterm, .xterm-screen { padding: 0px; }";
  document.body.append(unpadded, host);
  const resize = (c: number, r: number) => {
    fit(c, r);
    resized.get(host)?.();
  };
  return { host, resize };
}

const EVENTS: SessionEvents = {
  status: () => undefined,
  geometry: () => undefined,
  notice: () => undefined,
  follow: () => undefined,
  sight: () => undefined,
  ctrl: () => undefined,
  uncopied: () => undefined,
  link: () => undefined,
  text: () => undefined,
};

/** A terminal open in `host`, in the device's `settings`. */
const open = (
  env: StreamEnv,
  host: HTMLElement,
  settings: TerminalSettings = BUILT_IN,
  events: SessionEvents = EVENTS,
  copy: Copy | null = null,
  keepsTyped: () => boolean = () => true,
) =>
  openSession(
    host,
    env,
    {
      terminalId: "term",
      kind: () => "shell",
      keepsTyped,
      keyMap: () => DEFAULT_KEY_MAP,
      theme: "dark",
      colours: "bazhen",
      settings,
      lateFont: null,
      guardsClose: false,
      hasLongPress: false,
      copy: () => copy,
      leadOf: () => null,
    },
    events,
  );

/** Measures each letter as CELL, or twice as wide where it is drawn in Wide. */
function wideFont() {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function (
    this: HTMLElement,
  ) {
    const isWide = this.style.fontFamily.includes("Wide");
    return CELL.width * MEASURED_LETTERS * (isWide ? 2 : 1);
  });
}

/** Measures each letter as many px wide as its text's size. */
function sizedFont() {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function (
    this: HTMLElement,
  ) {
    return Number.parseFloat(this.style.fontSize) * MEASURED_LETTERS;
  });
}

const px = (length: string) => Number.parseFloat(length) || 0;
/** Gives each element the box its own style asks for, as xterm.js sizes its screen. */
function laidOut() {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (
    this: HTMLElement,
  ) {
    return new DOMRect(0, 0, px(this.style.width), px(this.style.height));
  });
}

const sized = (fontSize: number): TerminalSettings => ({ ...BUILT_IN, fontSize });

const WIDE: TerminalSettings = { ...BUILT_IN, fontFamily: '"Wide"' };

/** What the browser tests read of the terminal. */
const exposed = (name: string): unknown => {
  const view = Object(Reflect.get(Object(Reflect.get(globalThis, "bazhenViews")), "term"));
  return Reflect.apply(Reflect.get(view, name), undefined, []);
};

it("fits the grid again to a font it is given while it is open", () => {
  wideFont();
  const env = fakeStreams({ screen: "" });
  const { host } = box(132, 43);
  const session = open(env, host);
  const lastRoom = lastRoomReader(env);
  const opened = lastRoom();
  session.use(WIDE);
  const after = [lastRoom(), String(exposed("fontFamily")).split(",")[0]];
  session.close();
  expect([opened, after]).toEqual([{ cols: 132, rows: 43 }, [{ cols: 66, rows: 43 }, '"Wide"']]);
});

/** How many times a view told the fake daemon its size. */
const asked = () => [Reflect.get(globalThis, "storyRooms")].flat().length;

it("asks the daemon for one resize for a font of another size, and none for one of the same", async () => {
  wideFont();
  vi.useFakeTimers();
  const { host } = box(132, 43);
  const session = open(fakeStreams({ screen: "" }), host);
  const settled = async (settings: TerminalSettings) => {
    session.use(settings);
    await vi.advanceTimersByTimeAsync(ROOM_HELD_MS * 2);
    return asked();
  };
  const opened = await settled(BUILT_IN);
  const same = await settled({ ...BUILT_IN, fontFamily: '"Narrow"' });
  const wide = await settled(WIDE);
  const again = await settled({ ...WIDE, optionIsMeta: true });
  session.close();
  vi.useRealTimers();
  expect([same - opened, wide - same, again - wide]).toEqual([0, 1, 0]);
});

it("draws in the size the device chose, and in its default once that is forgotten", () => {
  const { host } = box(132, 43);
  const session = open(fakeStreams({ screen: "" }), host, sized(20));
  const chosen = exposed("font");
  session.use(BUILT_IN);
  const unset = exposed("font");
  session.close();
  expect([chosen, unset]).toEqual([20, 14]);
});

it("asks the daemon for one resize for a text size chosen, and for a few in a row, in the columns the last leaves", async () => {
  sizedFont();
  vi.useFakeTimers();
  // 1400px wide.
  const { host } = box(140, 43);
  const session = open(fakeStreams({ screen: "" }), host);
  const settled = async (settings: TerminalSettings) => {
    session.use(settings);
    await pass(ROOM_HELD_MS * 2);
    return { asked: asked(), room: lastAsked() };
  };
  const opened = await settled(BUILT_IN);
  const larger = await settled(sized(20));
  const same = await settled({ ...sized(20), optionIsMeta: true });
  session.use(sized(18));
  session.use(sized(16));
  const smallest = await settled(sized(10));
  session.close();
  vi.useRealTimers();
  expect([opened, larger, same, smallest].map(({ room }) => room)).toEqual([
    "100x43",
    "70x43",
    "70x43",
    "140x43",
  ]);
  expect([larger, same, smallest].map((each) => each.asked - opened.asked)).toEqual([1, 1, 2]);
});

it.each([
  ["larger than fits", 20, { font: 11, scaled: true, room: "70x43" }],
  ["the smallest", 10, { font: 10, scaled: false, room: "140x43" }],
])(
  "shrinks another view's grid to fit from a text size %s, and asks for the room it has in its own",
  async (_, size, drawn) => {
    sizedFont();
    laidOut();
    vi.useFakeTimers();
    // 1400px wide, where 120 columns fit at 11px each.
    const { host } = box(140, 43);
    const sights: boolean[] = [];
    const grid = { cols: 120, rows: 20 };
    const env = fakeStreams({ screen: "", grid, drivenFrom: "Desktop" });
    const session = open(env, host, BUILT_IN, {
      ...EVENTS,
      sight: ({ scaled }) => void sights.push(scaled),
    });
    await pass(ROOM_HELD_MS * 2);
    session.use(sized(size));
    await pass(ROOM_HELD_MS * 2);
    const now = { font: exposed("font"), scaled: sights.at(-1), room: lastAsked() };
    session.close();
    vi.useRealTimers();
    expect(now).toEqual(drawn);
  },
);

it("takes a text size chosen off the page once it is shown again", () => {
  sizedFont();
  const env = fakeStreams({ screen: "" });
  const { host } = box(140, 43);
  const session = open(env, host);
  const { clientWidth } = host;
  const width = (value: number) =>
    Object.defineProperty(host, "clientWidth", { value, configurable: true });
  session.shown(false);
  width(0);
  session.use(sized(20));
  const lastRoom = lastRoomReader(env);
  const hidden = [lastRoom(), exposed("font")];
  width(clientWidth);
  session.shown(true);
  const shown = [lastRoom(), exposed("font")];
  session.close();
  expect([hidden, shown]).toEqual([
    [{ cols: 100, rows: 43 }, 14],
    [{ cols: 70, rows: 43 }, 20],
  ]);
});

it("takes a font it was given off the page once it is shown again", () => {
  wideFont();
  const env = fakeStreams({ screen: "" });
  const { host } = box(132, 43);
  const session = open(env, host);
  const { clientWidth } = host;
  const width = (value: number) =>
    Object.defineProperty(host, "clientWidth", { value, configurable: true });
  session.shown(false);
  width(0);
  session.use(WIDE);
  const lastRoom = lastRoomReader(env);
  const hidden = [lastRoom(), String(exposed("fontFamily")).includes("Wide")];
  width(clientWidth);
  session.shown(true);
  const shown = lastRoom();
  session.close();
  expect([hidden, shown]).toEqual([[{ cols: 132, rows: 43 }, false], { cols: 66, rows: 43 }]);
});

it("remembers the room a terminal opened in, and each it is resized to", () => {
  const env = fakeStreams({ screen: "" });
  const { host, resize } = box(132, 43);
  const session = open(env, host);
  const lastRoom = lastRoomReader(env);
  const opened = lastRoom();
  resize(90, 30);
  const after = lastRoom();
  session.close();
  expect([opened, after]).toEqual([
    { cols: 132, rows: 43 },
    { cols: 90, rows: 30 },
  ]);
});

/** What the views sent their program, and when they asked for the lease. */
const sent = () => [Reflect.get(globalThis, "storySent")].flat();
/** The size a view last told the fake daemon. */
const lastAsked = (): unknown => Reflect.get(globalThis, "storyRoom");

/** A shell that asked for focus reports, driven from a phone at its size. */
const ON_A_PHONE = {
  screen: "\x1b[?1004h$ ",
  grid: { cols: 40, rows: 20 },
  drivenFrom: "Phone",
};

const pass = (ms: number) => vi.advanceTimersByTimeAsync(ms);

/** What a view sent, by its type, or `input` for what goes to the program. */
const frameName = (data: unknown) =>
  typeof data === "string" ? String(Reflect.get(Object(JSON.parse(data)), "type")) : "input";

/** Calls one of the fake daemon's levers, as `storyDrops`. */
const story = (lever: string) => Reflect.apply(Reflect.get(globalThis, lever), undefined, []);

/** The shell on a phone, open here too, attached, and drawn. */
async function openHere(scene: Partial<Parameters<typeof fakeStreams>[0]> = {}) {
  vi.useFakeTimers();
  const { host, resize } = box(132, 43);
  const env = fakeStreams({ ...ON_A_PHONE, ...scene });
  const frames: string[] = [];
  const socket: StreamEnv["socket"] = (path, events) => {
    const real = env.socket(path, events);
    return {
      send(data) {
        frames.push(frameName(data));
        real.send(data);
      },
      close: () => real.close(),
    };
  };
  const session = open({ ...env, socket }, host);
  await pass(ROOM_HELD_MS * 2);
  frames.length = 0;
  /** Does `type` with the main button, or another, in the third column and second row. */
  const mouse = (type: string, init: MouseEventInit = {}) => {
    const at = { clientX: 25, clientY: 30, bubbles: true, cancelable: true };
    host.querySelector(".xterm-screen")?.dispatchEvent(new MouseEvent(type, { ...at, ...init }));
  };
  /** Does `type` on the ground beside the grid, and says whether the page kept it from the browser. */
  const onGround = (type: string, init: MouseEventInit = {}) =>
    !host.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, ...init }));
  const close = () => {
    // xterm.js listens on the document until the button is up, past its terminal's close.
    mouse("mouseup");
    session.close();
    vi.useRealTimers();
  };
  return { session, resize, frames, mouse, onGround, close };
}

it("takes a terminal over once focus has stayed in it, telling its program of focus once", async () => {
  const { session, close } = await openHere();
  session.focus();
  const before = [...sent()];
  await pass(FOCUS_SETTLES_MS * 2);
  const focused = [...sent()];
  session.press("tab");
  const typed = [...sent()];
  close();
  expect([before, focused, typed]).toEqual([
    [],
    ["<engage>", "\x1b[I"],
    ["<engage>", "\x1b[I", "\t"],
  ]);
});

it("takes a terminal over once when a key comes before focus has stayed", async () => {
  const { session, close } = await openHere();
  session.focus();
  session.press("tab");
  await pass(FOCUS_SETTLES_MS * 4);
  const all = [...sent()];
  close();
  expect(all).toEqual(["<engage>", "\x1b[I", "\t"]);
});

it("leaves a terminal to the view that took it back since a key here", async () => {
  const { session, close } = await openHere();
  session.focus();
  session.press("tab");
  await pass(0);
  story("storyTaken");
  await pass(FOCUS_SETTLES_MS * 4);
  const all = [...sent()];
  close();
  expect(all).toEqual(["<engage>", "\x1b[I", "\t"]);
});

it("doesn't take over a terminal that left the page before focus had stayed", async () => {
  const { session, close } = await openHere();
  session.focus();
  session.shown(false);
  await pass(FOCUS_SETTLES_MS * 4);
  const all = [...sent()];
  close();
  expect(all).toEqual([]);
});

it("says the room it has now as it takes a terminal over, not once that has held", async () => {
  const { session, resize, frames, close } = await openHere();
  session.focus();
  await pass(FOCUS_SETTLES_MS - 10);
  resize(132, 25);
  const before = lastAsked();
  await pass(20);
  const taken = [lastAsked(), [...frames]];
  close();
  expect([before, taken]).toEqual(["132x43", ["132x25", ["resize", "engage", "input"]]]);
});

it("says the room it has now before a key that takes a terminal over", async () => {
  const { session, resize, frames, close } = await openHere();
  resize(132, 25);
  session.focus();
  session.press("tab");
  const typed = [lastAsked(), [...frames]];
  close();
  expect(typed).toEqual(["132x25", ["resize", "engage", "input", "input"]]);
});

it("leaves a terminal alone as its stream comes back, though focus came just before it was lost", async () => {
  const { session, frames, close } = await openHere();
  session.focus();
  await pass(FOCUS_SETTLES_MS / 2);
  story("storyDrops");
  await pass(FOCUS_SETTLES_MS * 10);
  const back = [...frames];
  close();
  expect([back.includes("hello"), back.includes("engage")]).toEqual([true, false]);
});

it("takes over a terminal as it attaches, though a key was pressed before it could be sent", async () => {
  vi.useFakeTimers();
  const { host } = box(132, 43);
  // As in an agent's, which keeps no key until then.
  const session = open(fakeStreams(ON_A_PHONE), host, BUILT_IN, EVENTS, null, () => false);
  session.focus();
  session.press("tab");
  await pass(FOCUS_SETTLES_MS * 2);
  const all = [...sent()];
  session.close();
  vi.useRealTimers();
  expect(all).toEqual(["<engage>", "\x1b[I"]);
});

it("comes back at the size it had, though a key was typed in the smaller room it had while away", async () => {
  const { session, resize, close } = await openHere();
  session.focus();
  const before = asked();
  story("storyDrops");
  resize(132, 38);
  session.press("tab");
  resize(132, 43);
  await pass(FOCUS_SETTLES_MS * 10);
  const rooms = [Reflect.get(globalThis, "storyRooms")].flat().slice(before);
  close();
  expect(rooms.map(({ room }) => room)).toEqual(["132x43"]);
});

it("keeps a new size until it has held, whatever is typed, where this view drives", async () => {
  const { session, resize, close } = await openHere();
  session.focus();
  session.press("tab");
  await pass(ROOM_HELD_MS);
  resize(100, 30);
  session.press("tab");
  const typed = lastAsked();
  await pass(ROOM_HELD_MS);
  const held = lastAsked();
  close();
  expect([typed, held]).toEqual(["132x43", "100x30"]);
});

/** A program that asked for the mouse, every move included, in the SGR encoding. */
const WITH_MOUSE = { screen: "\x1b[?1003h\x1b[?1006h" };
const PRESS = "\x1b[<0;3;2M";
const DRAG = "\x1b[<32;4;2M";
const RELEASE = "\x1b[<0;3;2m";
const HOVER = "\x1b[<35;4;2M";
const NEXT_CELL = { clientX: 35 };

it("only takes a terminal of another size with a press its program asked for, once released, and gives the program the next", async () => {
  const { mouse, close } = await openHere(WITH_MOUSE);
  mouse("mousedown", { buttons: 1 });
  mouse("mousemove", { buttons: 1, ...NEXT_CELL });
  await pass(CLICK_SETTLES_MS * 2);
  mouse("mouseup");
  const gesture = [...sent()];
  await pass(CLICK_SETTLES_MS);
  const taken = [...sent()];
  await pass(GRID_ARRIVES_MS);
  mouse("mousedown", { buttons: 1 });
  mouse("mousemove", { buttons: 1, ...NEXT_CELL });
  mouse("mouseup");
  const next = sent().slice(taken.length);
  close();
  expect([gesture, taken, next]).toEqual([[], ["<engage>"], [PRESS, DRAG, RELEASE]]);
});

/** What the program of a terminal like `scene` is sent for a click. */
async function pressIn(scene: Parameters<typeof openHere>[0]) {
  const { mouse, close } = await openHere({ ...WITH_MOUSE, ...scene });
  mouse("mousedown", { buttons: 1 });
  mouse("mouseup");
  const gesture = [...sent()];
  close();
  return gesture;
}

it("keeps a press from a program only where taking its terminal changes the size", async () => {
  const same = await pressIn({ grid: { cols: 132, rows: 43 } });
  const other = await pressIn({});
  expect([same, other]).toEqual([["<engage>", PRESS, RELEASE], []]);
});

it.each([
  ["the right button", { button: 2, buttons: 2 }, ["contextmenu", "mouseup"]],
  ["the right button on Windows", { button: 2, buttons: 2 }, ["mouseup", "contextmenu"]],
  ["the middle button", { button: 1, buttons: 4 }, ["mouseup"]],
  ["Ctrl-click on a Mac", { button: 0, buttons: 1, ctrlKey: true }, ["contextmenu", "mouseup"]],
])("takes a terminal its program was kept from a press of, on %s", async (_, init, then) => {
  const { mouse, close } = await openHere(WITH_MOUSE);
  mouse("mousedown", init);
  for (const type of then) mouse(type, { ...init, buttons: 0 });
  await pass(CLICK_SETTLES_MS - 1);
  const before = [...sent()];
  await pass(1);
  const after = [...sent()];
  close();
  expect([before, after]).toEqual([[], ["<engage>"]]);
});

it("keeps back a press made before the grid of its new size has come, and no longer", async () => {
  const { session, mouse, close } = await openHere(WITH_MOUSE);
  session.press("tab");
  await pass(0);
  const before = sent().length;
  mouse("mousedown", { buttons: 1 });
  mouse("mouseup");
  const early = sent().slice(before);
  await pass(GRID_ARRIVES_MS);
  mouse("mousedown", { buttons: 1 });
  mouse("mouseup");
  const later = sent().slice(before);
  close();
  expect([early, later]).toEqual([[], [PRESS, RELEASE]]);
});

it("keeps the rest of a press from a program whose terminal is taken before the release, though it never comes", async () => {
  const { session, mouse, close } = await openHere(WITH_MOUSE);
  mouse("mousedown", { buttons: 1 });
  session.press("tab");
  const before = [...sent()];
  mouse("mousemove", { buttons: 1, ...NEXT_CELL });
  const dragged = sent().slice(before.length);
  mouse("mousemove", { buttons: 0, ...NEXT_CELL });
  const moved = sent().slice(before.length);
  close();
  expect([before, dragged, moved]).toEqual([["<engage>", "\t"], [], [HOVER]]);
});

it("tells a program of focus that came with a press which only takes its terminal", async () => {
  const { mouse, close } = await openHere({ screen: `\x1b[?1004h${WITH_MOUSE.screen}` });
  mouse("mousedown", { buttons: 1 });
  mouse("mouseup");
  await pass(CLICK_SETTLES_MS);
  const all = [...sent()];
  close();
  expect(all).toEqual(["<engage>", "\x1b[I"]);
});

/** Whether the keys typed now go to a terminal. */
const isTerminalFocused = () => document.activeElement?.matches(".xterm-helper-textarea");

it("takes a terminal over with a click on the ground beside its grid, once released, telling its program only of focus", async () => {
  const { onGround, close } = await openHere({ screen: `\x1b[?1004h${WITH_MOUSE.screen}` });
  const kept = onGround("mousedown", { buttons: 1 });
  const focused = isTerminalFocused();
  await pass(CLICK_SETTLES_MS * 2);
  const down = [...sent()];
  onGround("mouseup");
  await pass(CLICK_SETTLES_MS * 2);
  const all = [...sent()];
  close();
  expect([kept, focused, down, all]).toEqual([true, true, [], ["<engage>", "\x1b[I"]]);
});

it("doesn't take a terminal over with the right button on the ground beside its grid", async () => {
  const { onGround, close } = await openHere(WITH_MOUSE);
  onGround("mousedown", { button: 2, buttons: 2 });
  onGround("mouseup", { button: 2 });
  await pass(CLICK_SETTLES_MS * 2);
  const all = [isTerminalFocused(), ...sent()];
  close();
  expect(all).toEqual([true]);
});

it("keeps focus in a terminal this view drives as the ground beside its grid is clicked", async () => {
  const { session, onGround, close } = await openHere(WITH_MOUSE);
  session.focus();
  session.press("tab");
  await pass(GRID_ARRIVES_MS);
  const before = sent().length;
  const kept = onGround("mousedown", { buttons: 1 });
  onGround("mouseup");
  await pass(CLICK_SETTLES_MS * 2);
  const after = [kept, isTerminalFocused(), sent().slice(before)];
  close();
  expect(after).toEqual([true, true, []]);
});

/** The listeners put on `emitter` from now on, by type, that are still on it. */
function listenersOn(emitter: Window | Document) {
  const on: { type: string; listener: unknown; signal: AbortSignal | undefined }[] = [];
  const add = emitter.addEventListener.bind(emitter);
  const remove = emitter.removeEventListener.bind(emitter);
  vi.spyOn(emitter, "addEventListener").mockImplementation(
    (
      type: string,
      listener: EventListenerOrEventListenerObject,
      options?: boolean | AddEventListenerOptions,
    ) => {
      const signal = typeof options === "object" ? options.signal : undefined;
      on.push({ type, listener, signal });
      add(type, listener, options);
    },
  );
  vi.spyOn(emitter, "removeEventListener").mockImplementation(
    (
      type: string,
      listener: EventListenerOrEventListenerObject,
      options?: boolean | EventListenerOptions,
    ) => {
      const at = on.findIndex((one) => one.type === type && one.listener === listener);
      if (at !== -1) on.splice(at, 1);
      remove(type, listener, options);
    },
  );
  return () => on.filter(({ signal }) => signal?.aborted !== true).map(({ type }) => type);
}

it("leaves no listener on the page once closed", async () => {
  const [onWindow, onDocument] = [listenersOn(window), listenersOn(document)];
  const { mouse, close } = await openHere(WITH_MOUSE);
  mouse("mousedown", { buttons: 1 });
  const during = [onWindow(), onDocument()].map((types) => types.includes("mouseup"));
  close();
  expect([during, onWindow(), onDocument()]).toEqual([[true, true], [], []]);
});

/** A program's write to the clipboard. */
const writes = (text: string) => `\x1b]52;c;${base64(text)}\x07`;

/** A terminal this view drives, focused, on a page with a clipboard that `copy` stands for. */
async function openCopying({
  scene = {},
  copy,
}: {
  scene?: Partial<Parameters<typeof fakeStreams>[0]>;
  copy?: Copy | null;
} = {}) {
  vi.useFakeTimers();
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  const { host } = box(80, 24);
  const copied: string[] = [];
  const told: unknown[] = [];
  const takes = async (text: string | Promise<string>) => void copied.push(await text);
  const session = open(
    fakeStreams({ screen: "$ ", ...scene }),
    host,
    BUILT_IN,
    { ...EVENTS, uncopied: (now) => told.push(now) },
    copy === undefined ? takes : copy,
  );
  await pass(ROOM_HELD_MS * 2);
  session.focus();
  await pass(0);
  const input = host.querySelector("textarea");
  return {
    session,
    copied,
    told,
    /** Has the program print `text`. */
    prints: async (text: string) => {
      Reflect.apply(Reflect.get(globalThis, "storyPrints"), undefined, [text]);
      await pass(20);
    },
    key: () => input?.dispatchEvent(new KeyboardEvent("keydown", { key: "Shift", bubbles: true })),
    press: (pointerType = "") =>
      host
        .querySelector(".xterm-screen")
        ?.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, pointerType })),
    /** Lets go of the mouse, wherever the drag took it. */
    release: () => document.body.dispatchEvent(new PointerEvent("pointerup", { bubbles: true })),
    blur: () => input?.blur(),
    close: () => {
      session.close();
      vi.useRealTimers();
    },
  };
}

/** Has the browser say whether the person pressed anything of late. */
const pressedOfLate = (isActive: boolean) =>
  vi.stubGlobal("navigator", Object.create(navigator, { userActivation: { value: { isActive } } }));

/** Makes the browser `vendor`'s, some seconds after the last press. */
const inBrowserOf = (vendor: string) =>
  vi.stubGlobal(
    "navigator",
    Object.create(navigator, {
      vendor: { value: vendor },
      userActivation: { value: { isActive: false } },
    }),
  );
const SAFARI = "Apple Computer, Inc.";

/**
 * A terminal in Safari whose program has the mouse: `held` has each copy its page asked for, as
 * its text or the error that ended it.
 */
async function openInSafari(scene: { screen: string } = WITH_MOUSE) {
  inBrowserOf(SAFARI);
  const held: unknown[] = [];
  const copy = async (text: string | Promise<string>) => {
    const at = held.push("open") - 1;
    held[at] = await Promise.resolve(text).catch((reason: unknown) => reason);
    await text;
  };
  return { ...(await openCopying({ scene, copy })), held };
}

it("copies what a program writes to the clipboard after a key or a press in its terminal, once for each", async () => {
  const t = await openCopying();
  await t.prints(writes("before any"));
  t.press();
  await t.prints(writes("dragged") + writes("again"));
  t.key();
  await t.prints(writes("keyed"));
  t.close();
  expect([t.copied, t.told.filter((now) => now !== null)]).toEqual([["dragged", "keyed"], []]);
});

it("copies nothing a program writes to a view that doesn't drive, has no focus, or whose page has none", async () => {
  const t = await openCopying();
  vi.spyOn(document, "hasFocus").mockReturnValue(false);
  t.press();
  await t.prints(writes("page away"));
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  t.blur();
  await t.prints(writes("no focus"));
  t.session.focus();
  await t.prints(writes("focused again, no press since"));
  t.press();
  story("storyTaken");
  await t.prints(writes("driven elsewhere"));
  t.close();
  expect([t.copied, t.told.filter((now) => now !== null)]).toEqual([[], []]);
});

it("copies nothing from the screen a view comes back to, and still takes the press before it", async () => {
  const t = await openCopying({ scene: { screen: writes("old") } });
  t.press();
  story("storyDrops");
  await pass(5000);
  await t.prints(writes("new"));
  t.close();
  expect(t.copied).toEqual(["new"]);
});

it("never answers a program that asks what the clipboard holds", async () => {
  const t = await openCopying();
  const before = sent().length;
  t.press();
  await t.prints("\x1b]52;c;?\x07");
  const answered = sent().slice(before);
  await t.prints(writes("after"));
  t.close();
  expect([answered, t.copied]).toEqual([[], ["after"]]);
});

it("offers a copy the browser wouldn't take, until the next key or press", async () => {
  pressedOfLate(false);
  const t = await openCopying();
  t.press();
  await t.prints(writes("late"));
  const late = t.told.at(-1);
  t.key();
  const cleared = t.told.at(-1);
  await t.prints(writes("later"));
  const later = t.told.at(-1);
  t.close();
  expect([t.copied, late, cleared, later]).toEqual([
    [],
    { text: "late", canCopy: true },
    null,
    { text: "later", canCopy: true },
  ]);
});

it("offers a copy the browser refused, unless a key or press came first", async () => {
  const refusals: (() => void)[] = [];
  const t = await openCopying({
    copy: () => new Promise((_, reject) => refusals.push(() => reject(new Error("refused")))),
  });
  t.press();
  await t.prints(writes("first"));
  refusals[0]?.();
  await pass(0);
  const first = t.told.at(-1);
  t.press();
  await t.prints(writes("second"));
  t.key();
  refusals[1]?.();
  await pass(0);
  t.close();
  expect([first, t.told.at(-1)]).toEqual([{ text: "first", canCopy: true }, null]);
});

it("copies what it offered once Copy is pressed, and says so where that is refused too", async () => {
  pressedOfLate(false);
  const copy = vi.fn<Copy>().mockResolvedValue();
  copy.mockRejectedValueOnce(new Error("refused"));
  const t = await openCopying({ copy });
  t.press();
  await t.prints(writes("late"));
  t.session.copyAgain();
  await pass(0);
  const refused = t.told.at(-1);
  t.key();
  await t.prints(writes("later"));
  t.session.copyAgain();
  await pass(0);
  t.session.copyAgain();
  await pass(0);
  t.close();
  expect([refused, copy.mock.calls, t.told.at(-1)]).toEqual([
    { text: "late", canCopy: false },
    [["late"], ["later"]],
    null,
  ]);
});

it("says what a page with no clipboard couldn't copy, and that a copy was too long", async () => {
  const none = await openCopying({ copy: null });
  none.press();
  await none.prints(writes("here"));
  none.close();
  const t = await openCopying();
  t.press();
  await t.prints(writes("a".repeat(MOST_COPIED_BYTES + 1)));
  await pass(1000);
  t.close();
  expect([none.told.at(-1), t.copied, t.told.at(-1)]).toEqual([
    { text: "here", canCopy: false },
    [],
    "too long",
  ]);
});

it("copies in Safari what a program answers a drag with, however long the drag, by a copy open since the press", async () => {
  const t = await openInSafari();
  t.press("mouse");
  const pressed = [...t.held];
  await pass(20_000);
  t.release();
  await t.prints(writes("dragged") + writes("again"));
  await pass(COPY_HELD_MS);
  t.close();
  expect([pressed, t.held, t.told]).toEqual([["open"], ["dragged"], []]);
});

it("ends an open copy with an error, saying nothing, on the next press or key, some seconds after the release, and as the terminal goes", async () => {
  const t = await openInSafari();
  const ended: unknown[] = [];
  const endsBy = async (act: () => unknown) => {
    await act();
    await pass(0);
    ended.push(t.held.filter((what) => what instanceof Error).length);
  };
  t.press("mouse");
  await endsBy(() => t.press("mouse"));
  await endsBy(() => t.key());
  t.press("mouse");
  await pass(COPY_HELD_MS * 2);
  t.release();
  await endsBy(() => pass(COPY_HELD_MS - 1));
  await endsBy(() => pass(1));
  t.press("mouse");
  await endsBy(() => t.blur());
  t.session.focus();
  t.press("mouse");
  await endsBy(() => t.session.close());
  vi.useRealTimers();
  expect([ended, t.held.length, t.told]).toEqual([[1, 2, 2, 3, 4, 5], 5, []]);
});

it("offers in Safari a copy that came before the release or long after it, and ends the one it held", async () => {
  const t = await openInSafari();
  t.press("mouse");
  await t.prints(writes("from before"));
  const before = t.told.at(-1);
  t.press("mouse");
  t.release();
  await pass(COPY_HELD_MS);
  await t.prints(writes("late"));
  const late = t.told.at(-1);
  t.press("mouse");
  t.release();
  await t.prints(writes("a".repeat(MOST_COPIED_BYTES + 1)));
  await pass(1000);
  t.close();
  expect([before, late, t.told.at(-1), t.held.map((what) => what instanceof Error)]).toEqual([
    { text: "from before", canCopy: true },
    { text: "late", canCopy: true },
    "too long",
    [true, true, true],
  ]);
});

it("gives a copy open in one terminal nothing that another's program copies", async () => {
  const t = await openInSafari();
  t.press("mouse");
  t.release();
  const other = await openInSafari();
  await other.prints(writes("elsewhere"));
  t.session.close();
  other.close();
  expect([t.held, t.told, other.held, other.told]).toEqual([[expect.any(Error)], [], [], []]);
});

it("offers once what an open copy was refused, whether at the press or as its text came", async () => {
  inBrowserOf(SAFARI);
  const told = [];
  for (const refused of [
    async () => Promise.reject(new Error("refused")),
    async (text: string | Promise<string>) => {
      await text;
      throw new Error("refused");
    },
  ]) {
    const on = await openCopying({ scene: WITH_MOUSE, copy: refused });
    on.press("mouse");
    await pass(100);
    on.release();
    await on.prints(writes("dragged"));
    await pass(COPY_HELD_MS);
    on.close();
    told.push(on.told);
  }
  const notice = [{ text: "dragged", canCopy: true }];
  expect(told).toEqual([notice, notice]);
});

it("opens a copy at a press only for a mouse, a program that has it, and Safari", async () => {
  const t = await openInSafari();
  for (const pointer of ["touch", "pen"]) {
    t.press(pointer);
    t.release();
  }
  t.key();
  t.close();
  const plain = await openInSafari({ screen: "$ " });
  plain.press("mouse");
  plain.close();
  inBrowserOf("Google Inc.");
  const copy = vi.fn<Copy>().mockResolvedValue();
  const elsewhere = await openCopying({ scene: WITH_MOUSE, copy });
  elsewhere.press("mouse");
  elsewhere.close();
  expect([t.held, plain.held, copy.mock.calls]).toEqual([[], [], []]);
});

const EDGE = "─".repeat(100);

it("reads Claude Code's prompt, and tells of each change of its screen", async () => {
  const { host } = box(100, 30);
  const { claude } = open(fakeStreams({ screen: `${EDGE}\r\n❯ \r\n${EDGE}\u001B[2;3H` }), host);
  await expect.poll(() => claude.prompt()).toBe("");
  const seen: (string | null)[] = [];
  const stop = claude.onDrawn(() => seen.push(claude.prompt()));
  const isSent = claude.type("Look");
  await expect.poll(() => seen).toEqual(["Look"]);
  stop();
  claude.type(" twice");
  await expect.poll(() => claude.prompt()).toBe("Look twice");
  expect([isSent, seen]).toEqual([true, ["Look"]]);
});

it("pastes only where the program takes a paste as one", async () => {
  const { host } = box(100, 30);
  const { claude } = open(fakeStreams({ screen: "$ " }), host);
  await expect.poll(() => claude.type("a")).toBe(true);
  const before = claude.paste("b\nc");
  Reflect.apply(Reflect.get(globalThis, "storyPrints"), undefined, ["\u001B[?2004h"]);
  await expect.poll(() => claude.paste("b\nc")).toBe(true);
  expect([before, sent().filter((data) => data !== "<engage>")]).toEqual([
    false,
    ["a", "\u001B[200~b\nc\u001B[201~"],
  ]);
});

/** A shell whose daemon answers once `attach` is called, with what is typed in it meanwhile. */
function openSlowly(
  scene: Partial<Parameters<typeof fakeStreams>[0]> = {},
  keepsTyped?: () => boolean,
) {
  vi.useFakeTimers();
  const { host } = box(132, 43);
  let visible = true;
  const looks = new Set<() => void>();
  const env = fakeStreams({ screen: "$ ", drivenFrom: null, ...scene });
  const answers: (() => void)[] = [];
  const losses: (() => void)[] = [];
  const socket: StreamEnv["socket"] = (path, events) => {
    losses.push(() => events.close(1006));
    return env.socket(path, { ...events, open: () => void answers.push(() => events.open()) });
  };
  const notices: (string | null)[] = [];
  const session = open(
    {
      ...env,
      socket,
      visible: () => visible,
      onVisibility: (look) => {
        looks.add(look);
        return () => void looks.delete(look);
      },
    },
    host,
    BUILT_IN,
    { ...EVENTS, notice: (said) => void notices.push(said) },
    null,
    keepsTyped,
  );
  session.focus();
  const input = host.querySelector("textarea");
  if (input === null) throw new Error("the terminal has no input");
  return {
    session,
    input,
    notices,
    type: (text: string) => session.claude.type(text),
    paste(text: string, type = "text/plain", file: File | null = null) {
      const clipboardData = new DataTransfer();
      clipboardData.setData(type, text);
      if (file !== null) clipboardData.items.add(file);
      input.dispatchEvent(
        new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }),
      );
    },
    lose: () => losses.at(-1)?.(),
    toBackground() {
      visible = false;
      for (const look of looks) look();
      visible = true;
      for (const look of looks) look();
    },
    async attach() {
      await pass(0);
      for (const answer of answers.splice(0)) answer();
      await pass(10);
    },
    close() {
      session.close();
      vi.useRealTimers();
    },
  };
}

type SlowShell = ReturnType<typeof openSlowly>;

/** What the program was sent, less the asks for the lease. */
const typedIn = () =>
  sent()
    .filter((each) => each !== "<engage>")
    .join("");

it("sends what is typed in a shell before it is attached once it is, in order, before what follows", async () => {
  const shell = openSlowly();
  shell.type("ec");
  shell.session.press("tab");
  const before = typedIn();
  await shell.attach();
  shell.type("o");
  const all = typedIn();
  shell.close();
  expect([before, all, shell.notices]).toEqual(["", "ec\to", []]);
});

it("takes a shell another view drives over once, with this window's size, as what was typed lands", async () => {
  const shell = openSlowly(ON_A_PHONE);
  shell.type("ls");
  await shell.attach();
  await pass(FOCUS_SETTLES_MS * 4);
  const all = [...sent()];
  shell.close();
  expect([all, lastAsked()]).toEqual([["<engage>", "\x1b[I", "ls"], "132x43"]);
});

it("sends a paste as the shell asks for one by the time it is attached", async () => {
  const shell = openSlowly({ screen: "\x1b[?2004h$ " });
  shell.type("a");
  shell.paste("one\ntwo");
  shell.type("b");
  await shell.attach();
  const all = typedIn();
  shell.close();
  expect(all).toBe("a\x1b[200~one\rtwo\x1b[201~b");
});

it("sends a link copied without a text as a paste, before the shell is attached and after", async () => {
  const shell = openSlowly({ screen: "\x1b[?2004h$ " });
  shell.paste("https://example.com/1", "text/uri-list");
  await shell.attach();
  const early = typedIn();
  shell.paste("https://example.com/2", "text/uri-list");
  const all = typedIn();
  shell.close();
  expect([early, all.slice(early.length)]).toEqual([
    "\x1b[200~https://example.com/1\x1b[201~",
    "\x1b[200~https://example.com/2\x1b[201~",
  ]);
});

it("sends an empty paste for a picture with an address, which has an agent look for the picture, and the link of a link", async () => {
  const shell = openSlowly({ screen: "\x1b[?2004h$ " });
  await shell.attach();
  const picture = new File(["x"], "image.png", { type: "image/png" });
  shell.paste("https://example.com/cat.png", "text/uri-list", picture);
  shell.paste("https://example.com/1", "text/uri-list");
  const all = typedIn();
  shell.close();
  expect(all).toBe("\x1b[200~\x1b[201~\x1b[200~https://example.com/1\x1b[201~");
});

it("sends no answer of its own to what the first screen asks a terminal, only what was typed", async () => {
  // Where the cursor is, what the terminal is, its background, and to be told of focus.
  const shell = openSlowly({ screen: "\x1b[6n\x1b[c\x1b]11;?\x07\x1b[?1004h$ " });
  shell.type("ls");
  await shell.attach();
  const all = withoutEventReports(typedIn());
  shell.close();
  expect(all).toBe("ls");
});

it("drops all that waited too long for a shell, says so once it is attached, until the next key", async () => {
  const shell = openSlowly();
  shell.type("rm -r ");
  await pass(KEPT_FOR_MS);
  shell.type("build");
  await shell.attach();
  const said = [...shell.notices];
  shell.type("x");
  const all = typedIn();
  shell.close();
  expect([said, all, shell.notices]).toEqual([[NOT_SENT], "x", [NOT_SENT, null]]);
});

it.each([
  ["its first connection is lost", async (shell: SlowShell) => shell.lose()],
  [
    "the person leaves it",
    async ({ session }: SlowShell) => {
      session.shown(false);
      await pass(0);
      session.shown(true);
    },
  ],
  ["its page goes to the background", async (shell: SlowShell) => shell.toBackground()],
])("drops what is typed in a shell before it is attached when %s", async (_, happen) => {
  const shell = openSlowly();
  shell.type("ls");
  await happen(shell);
  await pass(1_000);
  await shell.attach();
  shell.type("x");
  const all = typedIn();
  shell.close();
  expect(all).toBe("x");
});

it("keeps what is typed in a shell moved on the page in one turn", async () => {
  const shell = openSlowly();
  shell.type("ls");
  shell.session.shown(false);
  shell.session.shown(true);
  await shell.attach();
  const all = typedIn();
  shell.close();
  expect(all).toBe("ls");
});

it.each([
  ["for an agent's terminal", () => false],
  [
    "for a shell that has ended by the time it is attached",
    vi.fn<() => boolean>(() => false).mockReturnValueOnce(true),
  ],
])("sends nothing typed before it is attached %s", async (_, keepsTyped) => {
  const shell = openSlowly({}, keepsTyped);
  shell.type("y");
  await shell.attach();
  const all = typedIn();
  shell.close();
  expect(all).toBe("");
});

it.each([
  ["before it is attached", async () => undefined],
  ["once it is attached", (shell: SlowShell) => shell.attach()],
])("takes what was typed for it before it had focus, %s", async (_, first) => {
  const shell = openSlowly();
  await first(shell);
  const typed = keepTyped(window);
  typed.keep({ text: "l" });
  giveTyped(shell.input, typed);
  shell.type("s");
  await shell.attach();
  const all = typedIn();
  shell.close();
  expect(all).toBe("ls");
});
