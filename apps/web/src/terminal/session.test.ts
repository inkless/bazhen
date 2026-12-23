// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { StreamEnv } from "../client/terminal-stream.ts";
import { DEFAULT_KEY_MAP } from "./keymap.ts";
import { lastRoomReader } from "./last-room.fixture.ts";
import { ROOM_HELD_MS } from "./room.ts";
import { type SessionEvents, openSession } from "./session.ts";
import { BUILT_IN, type TerminalSettings } from "./settings.ts";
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
