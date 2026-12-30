// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import {
  type Here,
  type Platform,
  closeNotice,
  linkManifest,
  offersInstall,
  suggestsApp,
  thisPlatform,
} from "./install.ts";

const CHROME = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/157.0.0.0 Safari/537.36";
const SAFARI =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15";
const ANDROID =
  "Mozilla/5.0 (Linux; Android 16; Pixel 9) AppleWebKit/537.36 Chrome/157.0.0.0 Mobile Safari/537.36";

const linux: Platform = {
  host: "browser",
  os: "linux",
  coarse: false,
  maxTouchPoints: 0,
  userAgent: CHROME,
  mobile: false,
};
const mac: Platform = { ...linux, os: "mac", userAgent: SAFARI };
const PHONE =
  "Mozilla/5.0 (iPhone; CPU iPhone OS 26_2 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148 Safari/604.1";
const touch = { coarse: true, maxTouchPoints: 5, mobile: true };

describe("offering Bazhen as an installed app", () => {
  it("offers it on a desktop whose browser tabs keep Ctrl+W, a touch-screen laptop included", () => {
    const windows: Platform = { ...linux, os: "windows" };
    expect([linux, windows, { ...linux, maxTouchPoints: 10 }].map(offersInstall)).toEqual([
      true,
      true,
      true,
    ]);
  });

  it("leaves a Mac as it was, by its platform, whatever its user agent says", () => {
    expect([mac, { ...mac, userAgent: CHROME }].map(offersInstall)).toEqual([false, false]);
  });

  it("leaves a phone and a tablet as they were", () => {
    expect(
      [
        { ...mac, ...touch },
        { ...linux, ...touch, userAgent: ANDROID },
      ].map(offersInstall),
    ).toEqual([false, false]);
  });

  it("leaves Android with a mouse, as in a desktop mode, as it was", () => {
    expect(offersInstall({ ...linux, userAgent: ANDROID })).toBe(false);
  });

  it("leaves the desktop app as it was, which would keep its window open and not ask", () => {
    expect(offersInstall({ ...linux, host: "desktop" })).toBe(false);
  });

  it("leaves an Android tablet asking for the desktop site, with a Linux user agent, as it was", () => {
    expect(offersInstall({ ...linux, maxTouchPoints: 5, mobile: true })).toBe(false);
  });
});

const linked = () => document.querySelector('link[rel="manifest"]')?.getAttribute("href");

describe("linking the manifest", () => {
  afterEach(() => document.head.replaceChildren());

  it("links it where the app is offered", () => {
    linkManifest(document, linux);
    expect(linked()).toBe("/manifest.webmanifest");
  });

  it("links none where the app isn't offered", () => {
    const android: Platform = { ...linux, ...touch, userAgent: ANDROID };
    for (const platform of [mac, android, { ...mac, host: "desktop" as const }])
      linkManifest(document, platform);
    expect(linked()).toBeUndefined();
  });

  it.each([
    ["an iPhone", { ...mac, ...touch, userAgent: PHONE }],
    ["an iPad, which names itself a Mac", { ...mac, ...touch }],
    ["an iPad with a trackpad", { ...mac, ...touch, coarse: false }],
  ])("links it on %s, whose home screen then opens every page without Safari's bars", (_, on) => {
    linkManifest(document, on);
    expect(linked()).toBe("/manifest.webmanifest");
  });
});

it("reads this page's platform from its host and its browser", () => {
  expect(thisPlatform({ host: "desktop", os: "windows" })).toMatchObject({
    host: "desktop",
    os: "windows",
    userAgent: navigator.userAgent,
    maxTouchPoints: navigator.maxTouchPoints,
  });
});

describe("suggesting the app to a user who lost Ctrl+W to the tab", () => {
  const installable: Here = { secure: true, prompts: true, linked: true, inApp: false };

  it("suggests it where the browser can install Bazhen from this page", () => {
    expect(suggestsApp(installable)).toBe(true);
  });

  it("doesn't on a plain-http origin, in Firefox, without the manifest, or in the app itself", () => {
    expect(
      [
        { ...installable, secure: false },
        { ...installable, prompts: false },
        { ...installable, linked: false },
        { ...installable, inApp: true },
      ].map(suggestsApp),
    ).toEqual([false, false, false, false]);
  });
});

describe("what a terminal says after the user stays through a close", () => {
  const tab: Here = { secure: true, prompts: true, linked: true, inApp: false };

  it("in the app's window, that Ctrl+Shift+W closes it, since Ctrl+W already gets through", () => {
    expect(closeNotice({ ...tab, inApp: true })).toBe(
      "Ctrl+Shift+W closes this window. Ctrl+W alone reaches the terminal.",
    );
  });

  it("in a tab, that the tab took Ctrl+W, and the app where it can be installed", () => {
    expect([closeNotice(tab), closeNotice({ ...tab, prompts: false })]).toEqual([
      "Ctrl+W closes the tab, so the terminal can't get it. In Bazhen installed as an app, it can.",
      "Ctrl+W closes the tab, so the terminal can't get it.",
    ]);
  });
});
