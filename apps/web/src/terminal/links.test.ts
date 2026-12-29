// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeCanvas } from "./canvas.fixture.ts";
import { DEFAULT_KEY_MAP } from "./keymap.ts";
import type { Lead, LinkShown } from "./links.ts";
import { type Session, openSession } from "./session.ts";
import { BUILT_IN } from "./settings.ts";
import { fakeStreams } from "./terminal.fixture.ts";

const CELL = { width: 10, height: 20 };
const [COLS, ROWS] = [60, 10];
/** The letters xterm.js draws to measure one. */
const MEASURED_LETTERS = 32;

const sessions: Session[] = [];
beforeEach(() => {
  fakeCanvas();
  // happy-dom lays nothing out, so every letter is measured as CELL.
  const { prototype } = HTMLElement;
  vi.spyOn(prototype, "offsetWidth", "get").mockReturnValue(CELL.width * MEASURED_LETTERS);
  vi.spyOn(prototype, "offsetHeight", "get").mockReturnValue(CELL.height);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  // xterm.js listens on the document until the button is up, past its terminal's close.
  document.dispatchEvent(new MouseEvent("mouseup"));
  for (const session of sessions.splice(0)) session.close();
  document.body.replaceChildren();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const ESC = "\u001B";
const marked = (address: string, text: string) =>
  `${ESC}]8;;${address}${ESC}\\${text}${ESC}]8;;${ESC}\\`;
const WITH_MOUSE = `${ESC}[?1000h${ESC}[?1006h`;
const MAC = "MacIntel";

/** What the app makes of an address in these tests: http(s) alone, and it keeps what was opened. */
const leading =
  (opened: string[]) =>
  (address: string): Lead | null =>
    /^https?:/.test(address) ? { address, open: () => void opened.push(address) } : null;

/** What the last view sent its program. */
const sent = () => [Reflect.get(globalThis, "storySent")].flat();

/** A terminal of COLS by ROWS that shows `screen`, on `platform`. */
async function shown(screen: string, platform = "Linux x86_64") {
  vi.spyOn(navigator, "platform", "get").mockReturnValue(platform);
  const host = document.createElement("div");
  const unpadded = document.createElement("style");
  unpadded.textContent = ".xterm, .xterm-screen { padding: 0px; }";
  document.body.append(unpadded, host);
  Object.assign(host.style, { width: `${COLS * CELL.width + 8}px`, height: `${ROWS * 20}px` });
  const opened: string[] = [];
  const links: (LinkShown | null)[] = [];
  const env = fakeStreams({ screen });
  const session = openSession(
    host,
    env,
    {
      terminalId: "term",
      kind: () => "shell",
      keepsTyped: () => true,
      keyMap: () => DEFAULT_KEY_MAP,
      theme: "dark",
      colours: "bazhen",
      settings: BUILT_IN,
      lateFont: null,
      guardsClose: false,
      hasLongPress: false,
      copy: () => null,
      leadOf: leading(opened),
    },
    {
      status: () => undefined,
      geometry: () => undefined,
      notice: () => undefined,
      follow: () => undefined,
      sight: () => undefined,
      ctrl: () => undefined,
      uncopied: () => undefined,
      link: (now) => void links.push(now),
      text: () => undefined,
    },
  );
  sessions.push(session);
  const text = () => session.text().text;
  await expect.poll(text).not.toBe("");
  /** Sends the terminal a mouse event in the cell of `col` and `row`, from 0. */
  const mouse = (type: string, col: number, row = 0, init: MouseEventInit = {}) => {
    const at = { clientX: col * CELL.width + 5, clientY: row * CELL.height + 5 };
    host
      .querySelector(".xterm-screen")
      ?.dispatchEvent(
        new MouseEvent(type, { ...at, bubbles: true, cancelable: true, detail: 1, ...init }),
      );
  };
  const click = (col: number, row = 0, init: MouseEventInit = {}) => {
    mouse("mousemove", col, row, init);
    mouse("mousedown", col, row, { buttons: 1, ...init });
    mouse("mouseup", col, row, init);
  };
  /** What a browser sends for a tap: the finger's own events, then the mouse's. */
  const tap = (col: number, row = 0) => {
    host.dispatchEvent(new PointerEvent("pointerdown", { pointerType: "touch", bubbles: true }));
    click(col, row);
  };
  return { session, opened, links, mouse, click, tap };
}

/** What opens the link in the fourth cell of `screen`, each time it is said once the mouse is there. */
async function saidOf(screen: string, platform?: string) {
  const { mouse, links } = await shown(screen, platform);
  mouse("mousemove", 3);
  // Read at once: a terminal that draws again asks for the link under the mouse again.
  return links.map((link) => link?.by);
}

describe("a click on a link", () => {
  it("opens it with no question and no window opened without an address, which the desktop app refuses", async () => {
    const asked = vi.fn<typeof confirm>().mockReturnValue(true);
    const windows = vi.fn<typeof window.open>().mockReturnValue(null);
    vi.stubGlobal("confirm", asked);
    vi.stubGlobal("open", windows);
    const { click, opened } = await shown(marked("https://a.example/x", "the page"));
    click(3);
    expect([opened, asked.mock.calls, windows.mock.calls]).toEqual([
      ["https://a.example/x"],
      [],
      [],
    ]);
  });

  it("opens an address printed as plain text, whole from any row it is on, and no other text", async () => {
    const long = `https://a.example/${"x".repeat(70)}`;
    const { click, opened } = await shown(`see ${long}.`);
    click(1);
    click(6);
    click(20, 1);
    click(32, 1);
    expect(opened).toEqual([long, long]);
  });

  it("opens nothing the app has no lead for, marked or not", async () => {
    const asked = vi.fn<typeof confirm>();
    vi.stubGlobal("confirm", asked);
    const { click, opened } = await shown(
      `${marked("file:///etc/passwd", "a file")} ftp://a.example https://a.example/x`,
    );
    for (const col of [3, 10, 26]) click(col);
    expect([opened, asked.mock.calls]).toEqual([["https://a.example/x"], []]);
  });

  it("opens only by a plain click of the main button", async () => {
    const { mouse, click, opened } = await shown("https://a.example/x");
    click(3, 0, { button: 2 });
    click(3, 0, { button: 1 });
    click(3, 0, { shiftKey: true });
    click(3, 0, { altKey: true });
    click(3, 0, { detail: 2 });
    mouse("mousemove", 3);
    mouse("mousedown", 3, 0, { buttons: 1 });
    mouse("mousemove", 12, 0, { buttons: 1 });
    mouse("mouseup", 12);
    const otherwise = [...opened];
    click(3);
    expect([otherwise, opened]).toEqual([[], ["https://a.example/x"]]);
  });

  it("isn't a link's on a Mac with Ctrl, which asks for a menu there", async () => {
    const mac = await shown("https://a.example/x", MAC);
    mac.click(3, 0, { ctrlKey: true });
    expect(mac.opened).toEqual([]);
    mac.click(3, 0, { metaKey: true });
    expect(mac.opened).toEqual(["https://a.example/x"]);
  });
});

/** The reports of a press and its release in the fourth column of the first row. */
const PRESS = `${ESC}[<0;4;1M`;
const RELEASE = `${ESC}[<0;4;1m`;

/** Those of them the last view sent its program. */
const clicksSent = () => sent().filter((data) => data === PRESS || data === RELEASE);

describe("a link in a program that asked for the mouse", () => {
  it.each([
    ["Linux x86_64", { ctrlKey: true }, { metaKey: true }],
    [MAC, { metaKey: true }, { ctrlKey: true }],
  ])(
    "opens on %s by a click with its key, which the program isn't sent, and no other",
    async (platform, key, other) => {
      const { click, opened } = await shown(`${WITH_MOUSE}https://a.example/x`, platform);
      click(3);
      const plain = [[...opened], clicksSent()];
      click(3, 0, other);
      const before = sent().length;
      click(3, 0, key);
      expect([plain, opened, sent().slice(before)]).toEqual([
        [[], [PRESS, RELEASE]],
        ["https://a.example/x"],
        [],
      ]);
    },
  );

  it("opens by a tap, which the program isn't sent, and leaves it every other tap", async () => {
    const { tap, opened } = await shown(`${WITH_MOUSE}https://a.example/x\r\nabcdef`);
    tap(3);
    const link = [[...opened], sent().includes(PRESS)];
    tap(3, 1);
    expect([link, opened.length, sent().includes(`${ESC}[<0;4;2M`)]).toEqual([
      [["https://a.example/x"], false],
      1,
      true,
    ]);
  });

  it("opens again by a tap or a click at the same place, once the pointer was elsewhere on the page", async () => {
    const { tap, mouse, opened } = await shown("https://a.example/x");
    const again = () => {
      mouse("mousedown", 3, 0, { buttons: 1 });
      mouse("mouseup", 3);
    };
    tap(3);
    mouse("mouseleave", 3);
    tap(3);
    const byTaps = opened.length;
    mouse("mouseleave", 3);
    again();
    expect([byTaps, opened.length]).toEqual([2, 3]);
  });

  it("opens again at the same place in a program that asked for every move, with no word to it", async () => {
    const { mouse, click, opened } = await shown(
      `${ESC}[?1003h${ESC}[?1006habcdef https://a.example/x`,
    );
    const held = { ctrlKey: true };
    click(10, 0, held);
    mouse("mouseleave", 10);
    mouse("mousedown", 10, 0, { buttons: 1, ...held });
    mouse("mouseup", 10, 0, held);
    const reports = sent().filter((data) => String(data).startsWith(`${ESC}[<`));
    // The one real move, onto the link.
    expect([opened.length, reports]).toEqual([2, [`${ESC}[<51;11;1M`]]);
  });
});

describe("what is said of a link", () => {
  it("is a marked one's address while the mouse is on it, at the other end of the screen", async () => {
    const link = marked("https://a.example/x", "the page");
    const { mouse, links } = await shown(`${link}${"\r\n".repeat(8)}${link}`);
    mouse("mousemove", 3);
    mouse("mousemove", 20);
    mouse("mousemove", 3, 8);
    const at = { address: "https://a.example/x", by: "click" };
    expect(links).toEqual([{ ...at, isLow: false }, null, { ...at, isLow: true }]);
  });

  it("is at the end of the screen that a link over many rows leaves free", async () => {
    const long = `https://a.example/${"x".repeat(COLS * 5)}`;
    const { mouse, links } = await shown(`${WITH_MOUSE}${"\r\n".repeat(4)}${long}`);
    mouse("mousemove", 3, 4);
    expect(links).toEqual([{ address: long, by: "ctrl", isLow: true }]);
  });

  it("is nothing for an address in plain text, but the key where a program has the mouse", async () => {
    expect([
      await saidOf("https://a.example/x"),
      await saidOf(`${WITH_MOUSE}https://a.example/x`),
      await saidOf(`${WITH_MOUSE}https://a.example/x`, MAC),
    ]).toEqual([[], ["ctrl"], ["cmd"]]);
  });

  it("is the address after a tap, before it is opened, where the text is another", async () => {
    const { tap, session, opened, links } = await shown(
      `${marked("https://b.example/", "https://a.example/")} `,
    );
    tap(3);
    const asked = [links.at(-1), [...opened]];
    session.openLink();
    session.openLink();
    expect([asked, links.at(-1), opened]).toEqual([
      [{ address: "https://b.example/", by: "button", isLow: false }, []],
      null,
      ["https://b.example/"],
    ]);
  });

  it("is nothing after a tap on a marked link whose text is its address", async () => {
    const { tap, opened, links } = await shown(
      marked("https://a.example/x", "https://a.example/x"),
    );
    tap(3);
    expect([opened, links]).toEqual([["https://a.example/x"], []]);
  });

  it("goes with the next tap, a key, or the terminal", async () => {
    const t = await shown(marked("https://b.example/", "the page"));
    const ends: unknown[] = [];
    for (const end of [
      () => t.tap(30),
      () => t.session.press("tab"),
      () => t.session.shown(false),
    ]) {
      t.tap(3);
      end();
      ends.push(t.links.at(-1));
      t.session.openLink();
    }
    expect([ends, t.opened]).toEqual([[null, null, null], []]);
  });
});
