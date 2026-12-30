import type { DesktopAnswer, DesktopComputers, DesktopOpening } from "./desktop-bridge.ts";
import type { IpcMain } from "electron";

/** How long a page that has loaded may take to say that it listens, before it counts as too old to. */
export const LISTENS_MS = 2_000;

/** What this computer's page may ask, each checked as far as its kinds go. */
export interface Asks {
  add(destination: string, name: string | null): Promise<DesktopAnswer>;
  edit(id: string, name: string, destination: string): Promise<DesktopAnswer>;
  giveUp(): void;
  move(id: string, to: number): void;
  remove(id: string): void;
}

/** A page as the bridge needs it: Electron's `WebContents`. */
export interface BridgedPage {
  /** What this page alone sends. `ipcMain` hears every page. */
  readonly ipc: Pick<IpcMain, "handle">;
  readonly mainFrame: { readonly url: string; send(channel: string, what: unknown): void };
  on(event: "did-navigate" | "did-finish-load", listener: () => void): unknown;
}

/**
 * Whether `frame` is Bazhen's page itself, at `origin`: no frame in it, which shows a file, no
 * notice of the app's, and no page that is on its way out.
 */
export const isPages = (
  frame: { readonly url: string; readonly parent: unknown } | null,
  origin: string,
): boolean => frame !== null && frame.parent === null && isAt(frame.url, origin);

const isAt = (url: string, origin: string) => origin !== "" && URL.parse(url)?.origin === origin;

const unreadable = () => new Error("the app can't read what was asked");

const isText = (value: unknown): value is string => typeof value === "string";

/**
 * The bridge to `page`, this computer's, while it shows Bazhen's own page at `origin()`. It tells the
 * page of the computers and hears what is asked of them, each by its name and nothing by another.
 * `isOld` is told where the person asked for a dialog that the page there doesn't have.
 */
export function bridgeTo(
  page: BridgedPage,
  origin: () => string,
  asks: Asks,
  {
    appVersion,
    isOld,
    after,
  }: {
    appVersion: string;
    isOld: () => void;
    after: (ms: number, run: () => void) => void;
  },
) {
  /** Whether the page that is there asked to be told. */
  let isListening = false;
  /** Which page that is, as one follows another. */
  let turn = 0;
  let now: DesktopComputers | null = null;
  /** What the page was told last, to tell it news alone. */
  let told = "";
  /** What the person asked for, until the page is there to open it. */
  let wanted: DesktopOpening | null = null;
  let hasLoaded = false;

  const isHere = () => isAt(page.mainFrame.url, origin());
  const send = (channel: string, what: unknown) => {
    if (isListening && isHere()) page.mainFrame.send(channel, what);
  };
  const tell = () => {
    const news = JSON.stringify(now);
    if (!isListening || now === null || news === told) return;
    told = news;
    send("computers", now);
  };
  const open = () => {
    // On its way out for a notice, the page would lose it.
    if (wanted === null || !isHere()) return;
    if (isListening) {
      send("open", wanted);
      wanted = null;
    } else if (hasLoaded) {
      wanted = null;
      isOld();
    }
  };

  page.on("did-navigate", () => {
    turn += 1;
    isListening = false;
    hasLoaded = false;
    told = "";
    // The page that asked is gone, and no one would read the answer.
    asks.giveUp();
  });
  page.on("did-finish-load", () => {
    const at = turn;
    after(LISTENS_MS, () => {
      if (at !== turn) return;
      hasLoaded = true;
      open();
    });
  });

  const hear = (channel: string, act: (...said: unknown[]) => unknown) =>
    page.ipc.handle(channel, ({ senderFrame }, ...said) => {
      if (!isPages(senderFrame, origin())) throw new Error("only Bazhen's own page may ask this");
      return act(...said);
    });
  hear("listen", () => {
    isListening = true;
    told = "";
    tell();
    open();
  });
  hear("app-version", () => appVersion);
  hear("add", (destination, name) => {
    if (!isText(destination) || (name !== null && !isText(name))) throw unreadable();
    return asks.add(destination, name);
  });
  hear("edit", (id, name, destination) => {
    if (!isText(id) || !isText(name) || !isText(destination)) throw unreadable();
    return asks.edit(id, name, destination);
  });
  hear("give-up", () => asks.giveUp());
  hear("move", (id, to) => {
    if (!isText(id) || typeof to !== "number" || !Number.isInteger(to)) throw unreadable();
    asks.move(id, to);
  });
  hear("remove", (id) => {
    if (!isText(id)) throw unreadable();
    asks.remove(id);
  });

  return {
    /** Tells the page how it stands with the computers, if that is news to it. */
    tell: (computers: DesktopComputers) => {
      now = computers;
      tell();
    },
    /** Has the page open what the person asked for, once it is there. */
    open: (what: DesktopOpening) => {
      wanted = what;
      open();
    },
    /** The person went on to something else. */
    drop: () => {
      wanted = null;
    },
    /** Whether the person waits for a page that isn't there. */
    isAwaited: () => wanted !== null,
  };
}
export type Bridge = ReturnType<typeof bridgeTo>;
