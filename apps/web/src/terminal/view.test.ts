// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from "vitest";
import { PING_EVERY_MS, type StreamEnv } from "../client/terminal-stream.ts";
import { fakeCanvas } from "./canvas.fixture.ts";
import { DEFAULT_KEY_MAP } from "./keymap.ts";
import { BUILT_IN } from "./settings.ts";
import { fakeStreams } from "./terminal.fixture.ts";
import { type Look, type TerminalView, showTerminal, shownSession } from "./view.ts";

/** A font that has loaded: happy-dom has no fonts. */
class LoadedFont {
  load() {
    return Promise.resolve(this);
  }
}

/** A loaded machine can take seconds, and a test attaches twice. */
const ATTACHES = { timeout: 10_000 };
const LIMIT_MS = 30_000;

const views: TerminalView[] = [];

beforeEach(() => {
  fakeCanvas();
  vi.stubGlobal("FontFace", LoadedFont);
  const fonts = Object.assign(new EventTarget(), { add: () => undefined });
  Object.defineProperty(document, "fonts", { configurable: true, value: fonts });
});

afterEach(() => {
  for (const view of views.splice(0)) view.hide();
  document.body.replaceChildren();
  Reflect.deleteProperty(document, "fonts");
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const LOOK: Look = {
  kind: "shell",
  keepsTyped: true,
  theme: "dark",
  colours: "bazhen",
  keyMap: DEFAULT_KEY_MAP,
  settings: BUILT_IN,
  hasLongPress: false,
  copy: null,
  leadOf: () => null,
  showText: () => undefined,
};
const boundTo = (text: string): Look => ({ ...LOOK, keyMap: new Map([["ctrl+j", text]]) });

/** What the fake daemon leaves for a test under `name`. */
const story = (name: string): unknown => Reflect.get(globalThis, name);

/** A terminal open on the page and attached to a fake daemon's. */
async function shown(look: Look, env: StreamEnv = fakeStreams({ screen: "$ " })) {
  const parent = document.createElement("div");
  document.body.append(parent);
  const view = showTerminal(env, parent, {
    terminalId: "term_story",
    generation: 1,
    look,
    guardsClose: false,
  });
  views.push(view);
  await expect.poll(() => view.state().status.kind, ATTACHES).toBe("attached");
  return { view, parent };
}

const holdsPaste = (parent: Element) => parent.querySelector("[data-holds-paste]") !== null;

it(
  "lays the input over the cursor's line of a terminal opened on a device with a long press",
  { timeout: LIMIT_MS },
  async () => {
    const { parent } = await shown({ ...LOOK, hasLongPress: true });
    expect(holdsPaste(parent)).toBe(true);
  },
);

it(
  "lays the input over the cursor's line of an open terminal while its device has a long press",
  { timeout: LIMIT_MS },
  async () => {
    const { view, parent } = await shown(LOOK);
    const seen = [holdsPaste(parent)];
    for (const hasLongPress of [true, false]) {
      view.look({ ...LOOK, hasLongPress });
      seen.push(holdsPaste(parent));
    }
    expect(seen).toEqual([false, true, false]);
  },
);

it("repaints for a new theme, and not for new keys alone", { timeout: LIMIT_MS }, async () => {
  const { view, parent } = await shown(LOOK);
  const seen = new MutationObserver(() => undefined);
  // xterm.js writes its colours to a style element of its own, afresh at each repaint.
  for (const style of parent.querySelectorAll("style")) seen.observe(style, { childList: true });
  view.look(boundTo("new"));
  const forKeys = seen.takeRecords().length;
  view.look({ ...boundTo("new"), theme: "light" });
  expect([forKeys, seen.takeRecords().length > 0]).toEqual([0, true]);
});

it(
  "sends what a key was bound to while the terminal was reconnecting",
  { timeout: LIMIT_MS },
  async () => {
    const { view, parent } = await shown(boundTo("old"));
    const press = () =>
      parent
        .querySelector("textarea")
        ?.dispatchEvent(new KeyboardEvent("keydown", { key: "j", ctrlKey: true, bubbles: true }));
    press();
    // Attachment can precede the first screen being drawn. A drop discards keys still waiting for it.
    await expect.poll(() => story("storySent"), ATTACHES).toEqual(["old"]);
    Reflect.apply(Object(story("storyDrops")), undefined, []);
    const lost = view.state().status.kind;
    view.look(boundTo("new"));
    await expect.poll(() => view.state().status.kind, ATTACHES).toBe("attached");
    press();
    expect([lost, story("storySent"), story("storyStreams")]).toEqual([
      "reconnecting",
      ["old", "new"],
      { opened: 2, closed: 0 },
    ]);
  },
);

it(
  "finds a terminal's session by its id only while it is on the page",
  { timeout: LIMIT_MS },
  async () => {
    const env = fakeStreams({ screen: "$ " });
    const parent = document.createElement("div");
    document.body.append(parent);
    const before = shownSession(env, "term_story");
    const view = showTerminal(env, parent, {
      terminalId: "term_story",
      generation: 1,
      look: LOOK,
      guardsClose: false,
    });
    await expect.poll(() => view.state().status.kind, ATTACHES).toBe("attached");
    const open = [shownSession(env, "term_story"), shownSession(env, "term_other")];
    const own = view.session();
    view.hide();
    const after = shownSession(env, "term_story");
    expect([before, own === null, open, after]).toEqual([null, false, [own, null], null]);
  },
);

it(
  "leaves no timer of its stream running once the test that showed it is over",
  { timeout: LIMIT_MS },
  async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const streams = fakeStreams({ screen: "$ " });
    const fired: number[] = [];
    // After every `afterEach`, the one of all tests too, which ends them.
    onTestFinished(() => {
      fired.length = 0;
      vi.advanceTimersByTime(PING_EVERY_MS);
      vi.useRealTimers();
      expect(fired).toEqual([]);
    });
    await shown(LOOK, {
      ...streams,
      setTimeout: (run, ms) =>
        streams.setTimeout(() => {
          fired.push(ms);
          run();
        }, ms),
    });
    vi.advanceTimersByTime(PING_EVERY_MS);
    expect(fired).toContain(PING_EVERY_MS);
  },
);
