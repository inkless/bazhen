// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { StreamEnv } from "../client/terminal-stream.ts";
import { DEFAULT_KEY_MAP } from "./keymap.ts";
import { lastRoomReader } from "./last-room.fixture.ts";
import { ROOM_HELD_MS } from "./room.ts";
import { type SessionEvents, openSession } from "./session.ts";
import { BUILT_IN, type TerminalSettings } from "./settings.ts";
import { FOCUS_SETTLES_MS } from "./take-on-focus.ts";
import { fakeStreams } from "./terminal.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const CELL = { width: 10, height: 20 };
/** The strip xterm.js's fit keeps for its scrollbar, in px. */
const SCROLLBAR_PX = 14;
/** The letters xterm.js draws to measure one. */
const MEASURED_LETTERS = 32;

const resized = new Map<Element, () => void>();
beforeEach(() => {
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
  };
  fit(cols, rows);
  const unpadded = document.createElement("style");
  unpadded.textContent = ".xterm { padding: 0px; }";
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
};

/** A terminal open in `host`, in the device's `settings`. */
const open = (env: StreamEnv, host: HTMLElement, settings: TerminalSettings = BUILT_IN) =>
  openSession(
    host,
    env,
    {
      terminalId: "term",
      kind: () => "shell",
      keyMap: () => DEFAULT_KEY_MAP,
      theme: "dark",
      settings,
      lateFont: null,
      guardsClose: false,
    },
    EVENTS,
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
async function openHere() {
  vi.useFakeTimers();
  const { host, resize } = box(132, 43);
  const env = fakeStreams(ON_A_PHONE);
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
  const close = () => {
    session.close();
    vi.useRealTimers();
  };
  return { session, resize, frames, close };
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
  const session = open(fakeStreams(ON_A_PHONE), host);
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
