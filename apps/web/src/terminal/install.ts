import { isAppleTouch } from "@bazhen/web-ui/keys.ts";
import { type Device, wantsKeyBar } from "./bar-keys.ts";

/** What the page runs in, as its host says. */
export interface Runs {
  readonly host: "browser" | "desktop";
  readonly os: "mac" | "windows" | "linux" | "other";
}

/**
 * The key bar's device, what the page runs in on it, and whether its browser is a mobile one, which
 * an Android tablet asking for the desktop site still gives away by having `window.orientation`.
 */
export interface Platform extends Device, Runs {
  readonly mobile: boolean;
}

/**
 * Whether to offer Bazhen as an installed app for its keys, and guard closes in a tab: only on a
 * Linux, Windows or ChromeOS desktop, whose browser tabs keep Ctrl+W, Ctrl+T and Ctrl+N for
 * themselves, which an app window passes on to the terminal. A Mac doesn't lose those keys, and a
 * phone or a tablet is touch-first, so none of them gets the close guard. Nor does the desktop app,
 * as Electron keeps the window of a page that asks open, and shows no prompt.
 */
export const offersInstall = (platform: Platform): boolean =>
  platform.host === "browser" &&
  platform.os !== "mac" &&
  !platform.mobile &&
  !wantsKeyBar(platform) &&
  !/Android/.test(platform.userAgent);

export const thisPlatform = ({ host, os }: Runs): Platform => ({
  host,
  os,
  coarse: matchMedia("(pointer: coarse)").matches,
  maxTouchPoints: navigator.maxTouchPoints,
  userAgent: navigator.userAgent,
  mobile: "orientation" in window,
});

/** Whether this window is an installed app's, where Ctrl+W already reaches the terminal. */
export const inAppWindow = (): boolean => matchMedia("(display-mode: standalone)").matches;

/** What decides whether the browser can install Bazhen from this page now. */
export interface Here {
  /** Installing needs a secure origin: loopback, or HTTPS. */
  readonly secure: boolean;
  /** A Chromium browser, which can install a page; Firefox and Safari's desktop tabs can't. */
  readonly prompts: boolean;
  /** The manifest is linked, which a page loaded on a touch-first posture may lack until a reload. */
  readonly linked: boolean;
  readonly inApp: boolean;
}

/** Whether to tell a user who lost Ctrl+W to the tab that the installed app would pass it on. */
export const suggestsApp = (here: Here): boolean =>
  here.secure && here.prompts && here.linked && !here.inApp;

export const pageNow = (): Here => ({
  secure: isSecureContext,
  prompts: "onbeforeinstallprompt" in window,
  linked: document.querySelector('link[rel="manifest"]') !== null,
  inApp: inAppWindow(),
});

/**
 * What a terminal says after the user stays through a close Ctrl was down for. The app's window
 * passes Ctrl+W, Ctrl+T, Ctrl+N and Ctrl+Tab to the terminal, but Ctrl+Shift+W still closes it.
 */
export function closeNotice(here: Here): string {
  if (here.inApp) return "Ctrl+Shift+W closes this window. Ctrl+W alone reaches the terminal.";
  const lost = "Ctrl+W closes the tab, so the terminal can't get it.";
  return suggestsApp(here) ? `${lost} In Bazhen installed as an app, it can.` : lost;
}

/**
 * Links the web app manifest, where `offersInstall`, and on an iPhone and an iPad: without its scope,
 * Bazhen opened from their home screen has Safari's bars on every page but the one it was added at.
 */
export function linkManifest(page: Document, platform: Platform): void {
  const { host, userAgent, maxTouchPoints } = platform;
  const onHomeScreen = host === "browser" && isAppleTouch(userAgent, maxTouchPoints);
  if (!offersInstall(platform) && !onHomeScreen) return;
  const link = page.createElement("link");
  link.rel = "manifest";
  link.href = "/manifest.webmanifest";
  page.head.append(link);
}
