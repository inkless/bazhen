// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { DEFAULT_KEY_MAP } from "./keymap.ts";
import { lastRoomReader } from "./last-room.fixture.ts";
import { type SessionEvents, openSession } from "./session.ts";
import { BUILT_IN } from "./settings.ts";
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

it("remembers the room a terminal opened in, and each it is resized to", () => {
  const env = fakeStreams({ screen: "" });
  const { host, resize } = box(132, 43);
  const session = openSession(
    host,
    env,
    {
      terminalId: "term",
      kind: () => "shell",
      keyMap: () => DEFAULT_KEY_MAP,
      theme: "dark",
      settings: BUILT_IN,
      lateFont: null,
      guardsClose: false,
    },
    EVENTS,
  );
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
