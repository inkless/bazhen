import { BrowserWindow, app, nativeTheme, shell } from "electron";
import { readAddress, writeAddress } from "./address-file.ts";
import { originAt } from "./address.ts";
import { LOOK } from "./look.ts";
import { whereTo } from "./navigation.ts";
import { addressSent, isNotice, noticePage } from "./notice.ts";
import { mayUse } from "./permissions.ts";
import { countIn } from "./title.ts";

/** Chromium's code for a load that another took over, or that a guard below stopped. */
const ABORTED = -3;
/** Where the page goes when one of its notifications is clicked. */
const NOTIFIED_ROUTE = "/needs-you";

const ELSEWHERE = "Only an address on this computer works, such as 127.0.0.1:7900.";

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

/**
 * Opens the window onto the page of the daemon whose address `addressFile` keeps. The page gets
 * what it gets in a browser and no more: main reads its title and its address, and it can ask
 * main for nothing.
 */
export function openWindow(addressFile: string, spellcheck: boolean): BrowserWindow {
  let origin = readAddress(addressFile);
  let leavesNotice = false;

  const window = new BrowserWindow({
    title: "Bazhen",
    width: 1280,
    height: 800,
    minWidth: 480,
    minHeight: 400,
    backgroundColor: LOOK[nativeTheme.shouldUseDarkColors ? "dark" : "light"].bg,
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
  const host = () => new URL(origin).host;
  const notice = (says: string, address = host(), refused?: string) => {
    leavesNotice = true;
    load(noticePage({ says, address, ...(refused === undefined ? {} : { refused }) }));
  };
  const unanswered = () => `Bazhen isn't answering at ${host()}.`;
  const tryAddress = (typed: string) => {
    const next = originAt(typed);
    if (next === null) {
      notice(unanswered(), typed, ELSEWHERE);
      return;
    }
    if (next !== origin) writeAddress(addressFile, next);
    origin = next;
    load(`${origin}/`);
  };

  page.session.setPermissionRequestHandler((_page, permission, answer, details) => {
    answer(mayUse(permission, details.requestingUrl, origin));
  });
  page.session.setPermissionCheckHandler((_page, permission, asker) =>
    mayUse(permission, asker, origin),
  );

  page.setWindowOpenHandler(({ url }) => {
    const place = whereTo(url, origin);
    if (place === "window") load(url);
    if (place === "browser") openOutside(url);
    return { action: "deny" };
  });
  page.on("will-frame-navigate", (event) => {
    if (isNotice(page.getURL())) {
      event.preventDefault();
      const typed = addressSent(event.url);
      if (typed !== null) tryAddress(typed);
      return;
    }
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
    if (event.isMainFrame) notice(unanswered());
  });

  page.on("did-fail-load", (_event, code, _why, _url, isMainFrame) => {
    if (isMainFrame && code !== ABORTED) notice(unanswered());
  });
  page.on("render-process-gone", () => notice("Bazhen's page stopped working."));
  page.on("did-navigate", (_event, url) => {
    if (!leavesNotice || isNotice(url)) return;
    leavesNotice = false;
    // Or going back would leave Bazhen for the notice.
    page.navigationHistory.clear();
  });

  // Electron gives the page's own `window.focus()` no effect, so a click on a notification raises
  // nothing. This is what main sees of one.
  page.on("did-navigate-in-page", (_event, url, isMainFrame) => {
    if (isMainFrame && !window.isFocused() && new URL(url).pathname === NOTIFIED_ROUTE) {
      raise(window);
    }
  });
  // The page asks before it unloads so that a tab's Ctrl+W can't close a terminal by mistake.
  // This window has no such key, and Electron would refuse the close without asking.
  page.on("will-prevent-unload", (event) => event.preventDefault());

  window.on("page-title-updated", (_event, title) => {
    app.setBadgeCount(countIn(title));
  });

  load(`${origin}/`);
  return window;
}
