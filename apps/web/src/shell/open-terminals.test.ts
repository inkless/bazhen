// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useDeviceState } from "./device-settings.ts";
import { fakeDevice } from "./device-settings.fixture.ts";
import { AppKeysProvider } from "./keys/AppKeys.tsx";
import { ShortcutList } from "./keys/ShortcutList.tsx";
import { DeviceKeysContext, SettingsContext, StreamsContext } from "../terminal/streams.ts";
import { Terminal } from "../terminal/Terminal.tsx";
import { fakeCanvas } from "../terminal/canvas.fixture.ts";
import { fakeStreams } from "../terminal/terminal.fixture.ts";

// Option is only a Mac's. xterm.js reads the platform once, as it is imported, and takes a page whose
// `process` has a title for Node.
vi.hoisted(() => {
  Object.defineProperty(navigator, "platform", { value: "MacIntel" });
  Reflect.deleteProperty(Reflect.get(globalThis, "process"), "title");
});
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

beforeEach(() => {
  fakeCanvas();
  // happy-dom lays nothing out, and a font isn't taken by a terminal with no width.
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (
    this: HTMLElement,
  ) {
    return this.isConnected ? 800 : 0;
  });
  class LoadedFont {
    load() {
      return Promise.resolve(this);
    }
  }
  vi.stubGlobal("FontFace", LoadedFont);
  const fonts = Object.assign(new EventTarget(), { add: () => undefined });
  Object.defineProperty(document, "fonts", { configurable: true, value: fonts });
});

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  Reflect.deleteProperty(document, "fonts");
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** What the fake daemon leaves for a test under `name`. */
const story = (name: string): unknown => Reflect.get(globalThis, name);

/** The font the terminal is drawn in first. */
const font = () => {
  const view = Object(Reflect.get(Object(story("bazhenViews")), "term_story"));
  return String(Reflect.apply(Reflect.get(view, "fontFamily"), undefined, [])).split(",")[0];
};

/** A page over a device's settings, with a terminal while it `isShown`, and the shortcut list. */
async function page() {
  const { store } = fakeDevice();
  const env = fakeStreams({ screen: "$ " });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const terminal = createElement(Terminal, {
    terminalId: "term_story",
    generation: 1,
    kind: "shell",
    theme: "dark",
    label: "Shell",
  });
  const list = createElement(ShortcutList, {
    isOpen: true,
    onOpenChange: () => undefined,
    side: "end",
    apple: false,
  });
  function Page({ isShown }: { isShown: boolean }) {
    const { keys, terminal: settings } = useDeviceState(store).settings;
    return createElement(
      SettingsContext,
      { value: settings },
      createElement(
        DeviceKeysContext,
        { value: keys },
        createElement(AppKeysProvider, null, isShown ? terminal : null, list),
      ),
    );
  }
  const show = (isShown: boolean) =>
    act(async () =>
      root.render(createElement(StreamsContext, { value: env }, createElement(Page, { isShown }))),
    );
  await show(true);
  await vi.waitFor(() =>
    expect(document.querySelector(".terminal-well")?.getAttribute("aria-busy")).toBe("false"),
  );
  return { store, show };
}

/** Presses a key in the terminal. */
const press = (init: KeyboardEventInit) =>
  act(async () => {
    document
      .querySelector(".terminal-well textarea")
      ?.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
  });
const OPTION_B = { key: "∫", code: "KeyB", keyCode: 66, altKey: true };
const CTRL_J = { key: "j", code: "KeyJ", keyCode: 74, ctrlKey: true };

const listed = () =>
  [...document.querySelectorAll(".shortcut-row")].filter((row) =>
    row.textContent.includes("Sends your text"),
  ).length;

it.each([
  ["open", true, []],
  // Off the page it gives up the lease, which the next key asks for again.
  ["held off the page", false, ["<engage>"]],
] as const)(
  "takes the device's new keys, font and Option key in a terminal %s, on the stream it has",
  async (_, stays, engages) => {
    const { store, show } = await page();
    await press(OPTION_B);
    await press(CTRL_J);
    const before = [story("storySent"), listed(), font()].map((each) => structuredClone(each));
    await show(stays);
    await act(async () => {
      store.save("optionIsMeta", "true");
      store.save("keyMap", '{"ctrl+j": "mine"}');
      store.save("fontFamily", "Menlo");
    });
    await show(true);
    await press(OPTION_B);
    await press(CTRL_J);
    expect([before, story("storySent"), listed(), font(), story("storyStreams")]).toEqual([
      [["\n"], 0, '"JetBrainsMono NFM"'],
      ["\n", ...engages, "\x1bb", "mine"],
      1,
      '"Menlo"',
      { opened: 1, closed: 0 },
    ]);
  },
);
