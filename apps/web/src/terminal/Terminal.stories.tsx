import type { TuiTheme } from "@bazhen/protocol/web";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { KeyBar } from "./KeyBar.tsx";
import { Terminal } from "./Terminal.tsx";
import type { Copy } from "./clipboard-write.ts";
import { offersInstall, thisPlatform } from "./install.ts";
import { DEFAULT_KEY_MAP, type KeyMap } from "./keymap.ts";
import { CopyContext, GuardsCloseContext, KeyMapContext, StreamsContext } from "./streams.ts";
import { type Scene, fakeStreams } from "./terminal.fixture.ts";

export default { title: "Terminal", component: Terminal } satisfies StoryMeta;

const ESC = "\u001b";
const SCREEN = [
  `${ESC}[1m~/api${ESC}[0m on ${ESC}[35mmain${ESC}[0m`,
  "$ pnpm test",
  ` ${ESC}[32m✓${ESC}[0m routes ${ESC}[2m(12 tests)${ESC}[0m`,
  ` ${ESC}[31m✗${ESC}[0m session ${ESC}[2m(1 failed)${ESC}[0m`,
  "$ ",
].join("\r\n");

const headOf = (driven: ReactNode) => (
  <p
    style={{
      margin: 0,
      padding: "var(--space-12)",
      background: "var(--color-terminal-head)",
      color: "var(--color-terminal-text)",
      font: "var(--typography-body)",
    }}
  >
    api {driven}
  </p>
);

/** Whether the app would guard closes in this browser. */
const guardsClose = () =>
  offersInstall(
    thisPlatform({ host: "browser", os: navigator.platform.startsWith("Mac") ? "mac" : "linux" }),
  );

/** As the app's host copies, in a browser that has a clipboard. */
const copy: Copy | null =
  "clipboard" in navigator
    ? (text) =>
        typeof text === "string"
          ? navigator.clipboard.writeText(text)
          : navigator.clipboard.write([new ClipboardItem({ "text/plain": text })])
    : null;

/** A terminal over a fake daemon in `scene`, under a head that says who drives. */
function Shown({
  scene,
  theme: first = "dark",
  kind = "shell",
}: {
  scene: Scene;
  theme?: TuiTheme;
  kind?: "agent" | "shell";
}) {
  const [streams] = useState(() => fakeStreams(scene));
  const [terminalId, setTerminalId] = useState("term_story");
  const [generation, setGeneration] = useState(1);
  const [theme, setTheme] = useState(first);
  const [guards, setGuards] = useState(guardsClose);
  const [keyMap, setKeyMap] = useState<KeyMap>(DEFAULT_KEY_MAP);
  // A browser test shows another terminal in its place, starts another program in it, changes what
  // its keys send or the theme it is drawn in, or changes whether it guards closes, which hides it
  // and shows it again at once.
  useEffect(() => {
    Reflect.set(globalThis, "storyShows", setTerminalId);
    Reflect.set(globalThis, "storyTheme", setTheme);
    Reflect.set(globalThis, "storyKeys", (keys: Record<string, string>) =>
      flushSync(() => setKeyMap(new Map(Object.entries(keys)))),
    );
    Reflect.set(globalThis, "storyRestarts", () => setGeneration((n) => n + 1));
    Reflect.set(globalThis, "storyGuards", () => setGuards((is) => !is));
  }, []);
  return (
    <GuardsCloseContext value={guards}>
      <StreamsContext value={streams}>
        <KeyMapContext value={keyMap}>
          <CopyContext value={copy}>
            <div style={{ display: "flex", height: "20rem" }}>
              <Terminal
                terminalId={terminalId}
                generation={generation}
                kind={kind}
                theme={theme}
                label="api shell"
                head={headOf}
              />
            </div>
          </CopyContext>
        </KeyMapContext>
      </StreamsContext>
    </GuardsCloseContext>
  );
}

export const Driving = () => <Shown scene={{ screen: SCREEN }} />;

export const DrivingLight = () => <Shown scene={{ screen: SCREEN }} theme="light" />;

export const DrivenElsewhere = () => (
  <Shown
    scene={{
      // Its program asks for focus reports, which mustn't take the lease.
      screen: `${ESC}[?1004h${SCREEN}`,
      grid: { cols: 34, rows: 12 },
      drivenFrom: "Phone",
    }}
  />
);

/** A grid of the view's own size that nobody drives, whose program takes clicks: one takes it over. */
export const WatchingOwnSize = () => (
  <Shown scene={{ screen: `${ESC}[?1000h${ESC}[?1006h${SCREEN}`, drivenFrom: null }} />
);

const WIDE = Array.from({ length: 30 }, (_, n) => `${n + 1} `.padEnd(119, "·")).join("\r\n");

/** A grid too large at any size for a phone, so panned; shrunk to fit, or centred, on a desktop. */
export const WatchingLarger = () => (
  <Shown scene={{ screen: WIDE, grid: { cols: 120, rows: 30 }, drivenFrom: "Desktop" }} />
);

/** The same grid once the view that drove it has gone: it keeps its size, and nobody is named. */
export const WatchingUndriven = () => (
  <Shown scene={{ screen: WIDE, grid: { cols: 120, rows: 30 }, drivenFrom: null }} />
);

export const Reconnecting = () => <Shown scene={{ screen: SCREEN, after: "lost" }} />;

export const ReconnectingStuck = () => (
  <Shown
    scene={{
      screen: SCREEN,
      after: {
        type: "error",
        code: "unavailable",
        message: "attach failed: bazhen can't open this terminal: its holder can't be reached",
      },
    }}
  />
);

export const Ended = () => <Shown scene={{ screen: SCREEN, after: { type: "closed" } }} />;

export const Refused = () => (
  <Shown
    scene={{
      screen: SCREEN,
      after: { type: "error", code: "refused", message: "that terminal is gone" },
    }}
  />
);

const PAGER = {
  screen: `${ESC}[?1049h${ESC}[Hline 1${ESC}[12;1H:`,
  grid: { cols: 34, rows: 12 },
  drivenFrom: "Phone",
};

export const ShellFullScreen = () => <Shown scene={PAGER} />;

export const AgentFullScreen = () => <Shown scene={PAGER} kind="agent" />;

const HISTORY = Array.from({ length: 200 }, (_, n) => `line ${n + 1}`).join("\r\n");

/**
 * Ready once the scrollbar xterm.js shows for a moment after a scroll has come and gone. `back`
 * swipes past the top of the history, which is where it stops however often that is done.
 */
function History({ back = false }: { back?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const [ready, setReady] = useState(false);
  useEffect(() => {
    let faded = false;
    // Told of each change, as a look now and then can miss the scrollbar's whole showing.
    const fades = new MutationObserver((changes) => {
      if (changes.some(({ oldValue }) => oldValue?.split(" ").includes("visible"))) faded = true;
    });
    if (box.current !== null) {
      fades.observe(box.current, {
        subtree: true,
        attributeFilter: ["class"],
        attributeOldValue: true,
      });
    }
    const timer = setInterval(() => {
      const shown = box.current;
      const screen = shown?.querySelector(".xterm-screen");
      if (!shown || !screen) return;
      if (back && shown.querySelector(".terminal-live") === null) {
        const touch = (type: string, clientY: number) => {
          const finger = new Touch({ identifier: 1, target: screen, clientX: 0, clientY });
          screen.dispatchEvent(new TouchEvent(type, { touches: [finger], cancelable: true }));
        };
        faded = false;
        touch("touchstart", 0);
        touch("touchmove", 100_000);
        return;
      }
      if (faded && shown.querySelector(".scrollbar.visible") === null) {
        clearInterval(timer);
        setReady(true);
      }
    }, 50);
    return () => {
      clearInterval(timer);
      fades.disconnect();
    };
  }, [back]);
  return (
    <div ref={box} aria-busy={!ready}>
      <Shown scene={{ screen: HISTORY }} />
    </div>
  );
}

/** The bar a touch device has, which the gallery's browser isn't. */
export const TouchKeys = () => {
  const [ctrl, setCtrl] = useState(true);
  return (
    <div data-terminal="dark">
      {headOf(null)}
      <KeyBar ctrl={ctrl} onCtrl={setCtrl} onPress={() => setCtrl(false)} onCopyText={() => {}} />
    </div>
  );
};

export const LongHistory = () => <History />;

export const ScrolledBack = () => <History back />;
