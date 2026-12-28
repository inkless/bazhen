import { join } from "node:path";
import { BrowserWindow, app, nativeTheme, shell } from "electron";
import { findPage } from "./find.ts";
import { follow } from "./follow.ts";
import { groundIn } from "./ground.ts";
import { whereTo } from "./navigation.ts";
import { isNotice, noticePage } from "./notice.ts";
import { isApi, passFrom, withPass } from "./pass.ts";
import { mayUse } from "./permissions.ts";
import { countIn } from "./title.ts";
import { zoomedBy } from "./zoom.ts";

/** Chromium's code for a load that another took over, or that a guard below stopped. */
const ABORTED = -3;
/** Where the page goes when one of its notifications is clicked. */
const NOTIFIED_ROUTE = "/needs-you";

/** How often the app asks whether Bazhen runs, and where its page is. */
const LOOK_EVERY_MS = 2_000;
/** The origin while no page of Bazhen's is shown, which no address has. */
const NOWHERE = "";

/** Brings `window` up from wherever it is: hidden, minimised or behind others. */
export function raise(window: BrowserWindow): void {
  if (window.isMinimized()) window.restore();
  window.show();
  window.focus();
}

function openOutside(url: string): void {
  shell.openExternal(url).catch((error: unknown) => {
    console.error(`bazhen: the browser didn't open: ${String(error)}`);
  });
}

/** What the system is in now. */
const scheme = () => (nativeTheme.shouldUseDarkColors ? "dark" : "light");

/**
 * Opens the window onto the page of the daemon on `socket`, the person's own, whose id is `uid`.
 * The page gets what it gets in a browser and no more: main reads its title and its address, and
 * it can ask main for nothing.
 */
export function openWindow(socket: string, uid: number, spellcheck: boolean): BrowserWindow {
  let origin = NOWHERE;
  /** Where in Bazhen the page was last, to open it there again. */
  let route = "/";
  let leavesNotice = false;

  const ground = groundIn(join(app.getPath("userData"), "ground.json"));

  const window = new BrowserWindow({
    title: "Bazhen",
    // What Electron keeps the window's state under, in the app's data folder.
    name: "bazhen",
    windowStatePersistence: true,
    width: 1280,
    height: 800,
    minWidth: 480,
    minHeight: 400,
    backgroundColor: ground.opening(scheme()),
    webPreferences: {
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      webviewTag: false,
      spellcheck,
    },
  });
  const page = window.webContents;

  const load = (url: string) => {
    // A load that fails is `did-fail-load`'s to answer, below.
    page.loadURL(url).catch(() => undefined);
  };
  const following = follow({
    now: () => performance.now(),
    open: (at) => {
      origin = at;
      load(`${origin}${route}`);
    },
    say: (what) => {
      origin = NOWHERE;
      leavesNotice = true;
      load(noticePage(what));
    },
  });
  const pass = passFrom(socket, () => performance.now());
  const look = async () => {
    const found = await findPage(socket, uid);
    if (typeof found === "object") await pass.check(found.page);
    if (window.isDestroyed()) return;
    following.found(found);
    setTimeout(() => void look(), LOOK_EVERY_MS);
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
    send({ requestHeaders: isPages ? withPass(requestHeaders, pass.held()) : requestHeaders });
  });
  page.session.webRequest.onCompleted(({ url, statusCode }) => {
    if (statusCode === 401 && isApi(url, origin)) void pass.refused(origin);
  });

  page.setWindowOpenHandler(({ url }) => {
    const place = whereTo(url, origin);
    if (place === "window") load(url);
    if (place === "browser") openOutside(url);
    return { action: "deny" };
  });
  page.on("will-frame-navigate", (event) => {
    // A frame's own first page, which the page wrote into it.
    if (!event.isMainFrame && event.url.startsWith("about:")) return;
    const place = whereTo(event.url, origin);
    if (place === "window") return;
    event.preventDefault();
    if (place === "browser" && event.isMainFrame) openOutside(event.url);
  });
  page.on("will-redirect", (event) => {
    if (whereTo(event.url, origin) === "window") return;
    event.preventDefault();
    // Whatever sends the window elsewhere isn't Bazhen, which never does.
    if (event.isMainFrame) following.failed();
  });

  page.on("did-fail-load", (_event, code, _why, _url, isMainFrame) => {
    if (isMainFrame && code !== ABORTED) following.failed();
  });
  page.on("render-process-gone", () => {
    // Where it was may be what stopped it.
    route = "/";
    following.stopped();
  });
  const cameTo = (url: string) => {
    const { origin: at, pathname, search, hash } = new URL(url);
    if (at === origin) route = `${pathname}${search}${hash}`;
  };
  page.on("did-navigate", (_event, url) => {
    cameTo(url);
    if (!leavesNotice || isNotice(url)) return;
    leavesNotice = false;
    // Or going back would leave Bazhen for the notice.
    page.navigationHistory.clear();
  });

  // Electron gives the page's own `window.focus()` no effect, so a click on a notification raises
  // nothing. This is what main sees of one.
  page.on("did-navigate-in-page", (_event, url, isMainFrame) => {
    if (!isMainFrame) return;
    cameTo(url);
    if (!window.isFocused() && new URL(url).pathname === NOTIFIED_ROUTE) {
      raise(window);
    }
  });
  // Here and in no menu, so they are the same on every system. Chromium keeps the level itself, for
  // the next start too.
  page.on("before-input-event", (event, press) => {
    const level = zoomedBy(press, page.getZoomLevel(), process.platform === "darwin");
    if (level === null) return;
    event.preventDefault();
    page.setZoomLevel(level);
  });
  // The page asks before it unloads so that a tab's Ctrl+W can't close a terminal by mistake.
  // This window has no such key, and Electron would refuse the close without asking.
  page.on("will-prevent-unload", (event) => event.preventDefault());

  page.on("did-change-theme-color", (_event, colour) => {
    window.setBackgroundColor(ground.said(colour, scheme()));
  });

  window.on("page-title-updated", (_event, title) => {
    app.setBadgeCount(countIn(title));
  });

  void look();
  return window;
}
