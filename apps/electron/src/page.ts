import { fileURLToPath } from "node:url";
import { type Session, app, shell } from "electron";
import { type Asks, type Bridge, bridgeTo } from "./bridge.ts";
import { type Home, findPage } from "./find.ts";
import { findInPage } from "./find-in-page.ts";
import { follow } from "./follow.ts";
import { ASK, frameKeys } from "./frame-keys.ts";
import { keysOf } from "./keys.ts";
import { whereTo } from "./navigation.ts";
import { noticePage, noticeSays } from "./notice.ts";
import { type Bazhen, opening } from "./opening.ts";
import { type Asked, askedBy, isOwn } from "./own-page.ts";
import { type Pane, paneOf } from "./pane.ts";
import { ask } from "./ask.ts";
import { isApi, passFrom, withPass } from "./pass.ts";
import { type Clock, newest } from "./newest.ts";
import { mayUse } from "./permissions.ts";
import { stagePage, stageSays } from "./setup-page.ts";
import { zoomedBy } from "./zoom.ts";

/** Chromium's code for a load that another took over, or that a guard below stopped. */
const ABORTED = -3;
/** Where the page goes when one of its notifications is clicked. */
const NOTIFIED_ROUTE = "/needs-you";

/** How often the app asks whether Bazhen runs, and where its page is. */
const LOOK_EVERY_MS = 2_000;
/** The origin while no page of Bazhen's is shown, which no address has. */
const NOWHERE = "";
/** What gives this computer's page the bridge, and is given to no other view. */
const PRELOAD = fileURLToPath(new URL("./preload.cjs", import.meta.url));

const CLOCK: Clock = {
  now: () => performance.now(),
  after: (ms, run) => void setTimeout(run, ms),
};

/** What a page tells the window it is in. */
export interface Tells {
  titled(title: string): void;
  /** The page's own ground, or null where it says none. */
  coloured(colour: string | null): void;
  /** Another page came into its view, which has the keyboard only if the window gives it. */
  came(): void;
  /** It went where a click on one of its notifications takes it. */
  notified(): void;
  /** A link of the app's own was followed, in a page of the app's own in its view. */
  asked(asked: Asked): void;
}

/** What differs from one computer's page to another's. */
export interface Side {
  /** What it keeps things in: null for the app's own, which this computer's page has. */
  readonly session: Session | null;
  readonly spellcheck: boolean;
  /** Whether the page may have the browser's own `alert`, `confirm` and `prompt`. */
  readonly mayInterrupt: boolean;
  /** The script that runs before the page's own, with a way to the app; null for none. */
  readonly preload: string | null;
  /** Whether it may open the person's browser now. */
  mayOpenOutside(): boolean;
  /** The pass to add to what the page asks at its own address. */
  pass(): string | null;
  /** The page was refused. */
  refused(origin: string): void;
  /** The page couldn't be loaded. */
  failed(): void;
  /** The page's process ended. */
  stopped(): void;
  /** The page does nothing but tell the app its title or its colour again. */
  flooded(): void;
}

function openOutside(url: string): void {
  shell.openExternal(url).catch((error: unknown) => {
    console.error(`bazhen: the browser didn't open: ${String(error)}`);
  });
}

/**
 * A pane for one computer's page. The page gets what it gets in a browser and no more, but for
 * what `side` has preloaded: main reads its title, its colour and its address.
 */
export function pageView(side: Side, tells: Tells) {
  let origin = NOWHERE;
  /** Where in Bazhen the page was last, to open it there again. */
  let route = "/";
  let leavesNotice = false;

  const pane = paneOf({
    webPreferences: {
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      webviewTag: false,
      // The window gives the keyboard to the page it shows, and a page takes it from no other.
      focusOnNavigation: false,
      spellcheck: side.spellcheck,
      disableDialogs: !side.mayInterrupt,
      ...(side.session !== null && { session: side.session }),
      ...(side.preload !== null && { preload: side.preload }),
    },
  });
  const page = pane.webContents;

  const load = (url: string) => {
    // A load that fails is `did-fail-load`'s to answer, below.
    page.loadURL(url).catch(() => undefined);
  };
  const keys = keysOf(() => CLOCK.now());
  const lookAtKeys = () => {
    if (origin !== NOWHERE) void keys.look(origin, side.pass());
  };
  const inFrame = frameKeys({
    ask: () => page.mainFrame.executeJavaScript(ASK),
    // It fails for a page that is gone, which has no use for it.
    give: (event) => void page.mainFrame.executeJavaScript(event).catch(() => undefined),
  });
  const finder = findInPage(pane);
  const outside = (url: string) => {
    if (side.mayOpenOutside()) openOutside(url);
  };

  page.session.setPermissionRequestHandler((_page, permission, answer, details) => {
    answer(mayUse(permission, details.requestingUrl, origin));
  });
  page.session.setPermissionCheckHandler((_page, permission, asker) =>
    mayUse(permission, asker, origin),
  );

  page.session.webRequest.onBeforeSendHeaders(({ url, frame, requestHeaders }, send) => {
    // The page's own requests alone: a frame in it shows a file, which asks for nothing.
    const isPages = frame?.parent === null && isApi(url, origin);
    send({ requestHeaders: isPages ? withPass(requestHeaders, side.pass()) : requestHeaders });
  });
  page.session.webRequest.onCompleted(({ url, statusCode }) => {
    if (statusCode === 401 && isApi(url, origin)) side.refused(origin);
  });

  page.setWindowOpenHandler(({ url }) => {
    const place = whereTo(url, origin);
    if (place === "window") load(url);
    if (place === "browser") outside(url);
    return { action: "deny" };
  });
  page.on("will-frame-navigate", (event) => {
    // A frame's own first page, which the page wrote into it.
    if (!event.isMainFrame && event.url.startsWith("about:")) return;
    const place = whereTo(event.url, origin);
    if (place === "window") return;
    event.preventDefault();
    if (!event.isMainFrame) return;
    const asked = askedBy(event.url);
    // By what is in the window, not by `getURL`, which may name a page that is only on its way.
    if (asked !== null && isOwn(page.mainFrame.url)) tells.asked(asked);
    else if (place === "browser") outside(event.url);
  });
  page.on("will-redirect", (event) => {
    if (whereTo(event.url, origin) === "window") return;
    event.preventDefault();
    // Whatever sends the window elsewhere isn't Bazhen, which never does.
    if (event.isMainFrame) side.failed();
  });

  page.on("did-fail-load", (_event, code, _why, _url, isMainFrame) => {
    if (isMainFrame && code !== ABORTED) side.failed();
  });
  page.on("render-process-gone", () => {
    // Where it was may be what stopped it.
    route = "/";
    side.stopped();
  });
  const cameTo = (url: string) => {
    const { origin: at, pathname, search, hash } = new URL(url);
    if (at === origin) route = `${pathname}${search}${hash}`;
  };
  page.on("did-navigate", (_event, url) => {
    cameTo(url);
    lookAtKeys();
    tells.came();
    if (!leavesNotice || isOwn(url)) return;
    leavesNotice = false;
    // Or going back would leave Bazhen for the notice.
    page.navigationHistory.clear();
  });

  // Electron gives the page's own `window.focus()` no effect, so a click on a notification raises
  // nothing. This is what main sees of one.
  page.on("did-navigate-in-page", (_event, url, isMainFrame) => {
    if (!isMainFrame) return;
    const isFirst = route === "/";
    cameTo(url);
    // From / the page goes there by itself, as it is loaded.
    if (new URL(url).pathname === NOTIFIED_ROUTE && !isFirst) tells.notified();
  });
  // Here and in no menu, so they are the same on every system. Chromium keeps the level itself, for
  // the next start too.
  page.on("before-input-event", (event, press) => {
    // Ctrl or Cmd goes down before its key, so a change of config.toml counts from the next chord on.
    if (press.type === "keyDown" && /^(?:Control|Meta)$/.test(press.key)) lookAtKeys();
    const mac = process.platform === "darwin";
    const level = zoomedBy(press, page.getZoomLevel(), mac, keys.given(origin));
    if (level !== null) page.setZoomLevel(level);
    const isInFrame = page.focusedFrame !== null && page.focusedFrame !== page.mainFrame;
    // The page hears of a press in the bar that finds words as little as of one in a frame.
    const isUnheard = isInFrame || finder.hasKeyboard();
    if (level !== null || (isUnheard && inFrame.takes(press))) event.preventDefault();
  });
  // The page asks before it unloads so that a tab's Ctrl+W can't close a terminal by mistake.
  // This window has no such key, and Electron would refuse the close without asking.
  page.on("will-prevent-unload", (event) => event.preventDefault());

  const floods = () => {
    if (origin !== NOWHERE && !page.isDestroyed()) side.flooded();
  };
  const coloured = newest(CLOCK, (colour: string | null) => tells.coloured(colour), floods);
  const titled = newest(CLOCK, (title: string) => tells.titled(title), floods);
  page.on("did-change-theme-color", (_event, colour) => {
    finder.coloured(colour);
    coloured(colour);
  });
  page.on("page-title-updated", (_event, title) => titled(title));

  return {
    pane,
    /** Gives it the keyboard, or the bar that finds words in it, where that had it last. */
    focus: () => finder.focus(),
    /** Whether Bazhen's page is in the view, or on its way there, and no page of the app's own. */
    hasPage: () => origin !== NOWHERE,
    /** Where Bazhen's page is; empty while the view holds a page of the app's own. */
    origin: () => origin,
    /** Opens Bazhen's page at `at`, where in it the page was last. */
    open: (at: string) => {
      origin = at;
      load(`${origin}${route}`);
    },
    /** Shows `notice`, a page of the app's own, in its place. */
    say: (notice: string) => {
      origin = NOWHERE;
      leavesNotice = true;
      load(notice);
    },
  };
}

/** What this computer's page tells besides what each page does. */
export interface HomeTells extends Omit<Tells, "asked"> {
  found(home: Home): void;
  /** The person asked for a dialog that the page of an older Bazhen doesn't have. */
  isOld(): void;
}

/** This computer's page, and the bridge to it. */
export interface HomePage extends Pick<Bridge, "tell" | "open" | "drop"> {
  readonly pane: Pane;
  readonly focus: () => void;
  /**
   * Turns messages with the computer `daemonId` off in Bazhen here, where they are on. Where it can't
   * be done, the page goes on showing that computer with its switch on, for the person to do it.
   */
  readonly endMessages: (daemonId: string) => Promise<void>;
  /** What the notice in the page's place says; null while Bazhen's page is there. */
  notice(): string | null;
  /** Looks at once whether Bazhen runs, and starts none. */
  again(): void;
}

/** What this computer's page is opened with. */
export interface Here {
  /** Where the person's Bazhen answers unless a start of it says another place. */
  readonly socket: string;
  /** The person's own id. */
  readonly uid: number;
  readonly spellcheck: boolean;
  readonly bazhen: Bazhen;
}

/** A page of the app's own in the place of Bazhen's. */
interface Said {
  /** Its address, `isAwaited` as in `noticePage`. */
  page(isAwaited: boolean): string;
  readonly says: string;
  /** Hears what was pressed in it. */
  pressed(what: string): void;
}

/** The page of this computer's Bazhen, or what stands in its place until one answers. */
export function openHome(
  { socket: usual, uid, spellcheck, bazhen }: Here,
  tells: HomeTells,
  asks: Asks,
): HomePage {
  let socket = usual;
  /** Grows as `socket` changes: what was found at the one before is of no use then. */
  let turn = 0;
  const pass = passFrom(
    () => socket,
    () => performance.now(),
  );
  const { pane, focus, open, say, origin, hasPage } = pageView(
    {
      session: null,
      spellcheck,
      mayInterrupt: true,
      preload: PRELOAD,
      mayOpenOutside: () => true,
      pass: pass.held,
      refused: (at) => void pass.refused(at),
      failed: () => following.failed(),
      stopped() {
        if (!opener.showsAgain()) following.stopped();
      },
      flooded: () => following.stopped(),
    },
    { ...tells, asked: ({ what }) => said?.pressed(what) },
  );
  const page = pane.webContents;
  const bridge = bridgeTo(page, origin, asks, {
    appVersion: app.getVersion(),
    isOld: () => tells.isOld(),
    after: (ms, run) => CLOCK.after(ms, run),
  });
  /** The page of the app's own in the view; null while Bazhen's is. */
  let said: Said | null = null;
  const put = (next: Said) => {
    said = next;
    // A start may end once the window has gone.
    if (!page.isDestroyed()) say(next.page(bridge.isAwaited()));
  };
  const opener = opening({
    ...bazhen,
    after: (ms, run) => CLOCK.after(ms, run),
    show(stage) {
      put({
        page: (isAwaited) => stagePage(stage, isAwaited),
        says: stageSays(stage),
        pressed: (what) => opener.pressed(what),
      });
    },
    runs(at) {
      socket = at;
      turn += 1;
      following.left();
      void look();
    },
  });
  const following = follow({
    now: () => performance.now(),
    open(at) {
      said = null;
      open(at);
    },
    say(what) {
      if (what === "absent") {
        opener.absent();
        return;
      }
      put({
        page: (isAwaited) => noticePage(what, isAwaited),
        says: noticeSays(what),
        pressed: () => undefined,
      });
    },
  });
  let isLooking = false;
  let next: NodeJS.Timeout | undefined;
  const look = async () => {
    if (isLooking) return;
    isLooking = true;
    clearTimeout(next);
    const at = turn;
    const found = await findPage(socket, uid);
    if (typeof found === "object" && at === turn) {
      tells.found(found);
      await pass.check(found.page);
    }
    isLooking = false;
    if (page.isDestroyed()) return;
    if (at !== turn) {
      void look();
      return;
    }
    if (!opener.isHeld()) {
      if (found !== "absent") opener.answered();
      following.found(found);
    }
    next = setTimeout(() => void look(), LOOK_EVERY_MS);
  };
  void look();
  return {
    pane,
    focus,
    // Before the first look there is neither.
    notice: () => (hasPage() ? null : (said?.says ?? noticeSays("absent"))),
    again: () => void look(),
    tell: bridge.tell,
    open(what) {
      bridge.open(what);
      if (said !== null) say(said.page(true));
    },
    drop: bridge.drop,
    async endMessages(daemonId) {
      const [at, held] = [origin(), pass.held()];
      if (at === NOWHERE || held === null) return;
      const path = `/v1/computers/${encodeURIComponent(daemonId)}/disconnect`;
      await ask(at, path, "POST", held).catch(() => undefined);
    },
  };
}
