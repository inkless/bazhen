// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { desktopComputers, fakeBridge } from "./app-computers.fixture.ts";
import { browserHost, isDesktop, osOf } from "./host.ts";

/** The test's page, titled "Bazhen", with notifications only if `shown` gives them. */
function page(shown?: unknown): Window & typeof globalThis {
  window.document.title = "Bazhen";
  Object.defineProperty(window, "Notification", { value: shown, configurable: true });
  return window;
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(window, "Notification");
  Reflect.deleteProperty(window.document, "title");
});

/**
 * The title Chromium shows for `win`: each entry of the history keeps its own, which a step to it
 * brings back, and the page changes it only by a title other than the one it has itself.
 */
function titled(win: Window) {
  let own = win.document.title;
  let shown = own;
  let heard: string[] = [];
  Object.defineProperty(win.document, "title", {
    configurable: true,
    get: () => own,
    set(title: string) {
      if (title.trim() === own) return;
      own = title.trim();
      shown = own;
      heard.push(own);
    },
  });
  return {
    shown: () => shown,
    /**
     * Steps to an entry that kept `title`, and gives the two titles the page's last host says after
     * it. Those of the tests before share the window, and say theirs first.
     */
    stepTo(title: string) {
      shown = title;
      heard = [];
      win.dispatchEvent(new PopStateEvent("popstate"));
      return heard.slice(-2);
    },
  };
}

/** Notifications the person answered `permission` to, listing each one shown. */
function notifications(permission: NotificationPermission) {
  const shown: { title: string; body: string | undefined; closed: boolean; click(): void }[] = [];
  class Shown extends EventTarget {
    static readonly permission = permission;
    readonly #seen;
    constructor(title: string, options: NotificationOptions) {
      super();
      this.#seen = {
        title,
        body: options.body,
        closed: false,
        click: () => this.dispatchEvent(new Event("click")),
      };
      shown.push(this.#seen);
    }
    close() {
      this.#seen.closed = true;
    }
  }
  return { Notification: Shown, shown };
}

describe("browserHost", () => {
  it("tells the desktop window from a tab by the engine its user agent names", () => {
    const chrome = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/150.0.0.0";
    expect([chrome, `${chrome} Electron/45.8.2 Safari/537.36`].map(isDesktop)).toEqual([
      false,
      true,
    ]);
  });

  it("names the OS from the platform the browser gives", () => {
    expect(["MacIntel", "Win32", "Linux x86_64", "iPad", "FreeBSD"].map(osOf)).toEqual([
      "mac",
      "windows",
      "linux",
      "mac",
      "other",
    ]);
  });

  it("shows how many need the person in the title, and clears it at 0", () => {
    const win = page();
    const host = browserHost(win);
    host.badge(3);
    const counted = win.document.title;
    host.badge(0);
    expect([counted, win.document.title]).toEqual(["(3) Bazhen", "Bazhen"]);
  });

  it("names the computer in the title after the count, until it has no name", () => {
    const win = page();
    const host = browserHost(win);
    const titles = [
      () => host.named("Mac"),
      () => host.badge(2),
      () => host.named(null),
      () => host.badge(0),
    ].map((step) => {
      step();
      return win.document.title;
    });
    expect(titles).toEqual(["Mac · Bazhen", "(2) Mac · Bazhen", "(2) Bazhen", "Bazhen"]);
  });

  it("says how many need the person again once a step through the history brought an old title back", () => {
    const win = page();
    const tab = titled(win);
    const host = browserHost(win);
    const stepped = [
      { count: 0, kept: "(1) Bazhen" },
      { count: 2, kept: "Bazhen" },
    ].map(({ count, kept }) => {
      host.badge(count);
      return tab.stepTo(kept).map((title) => title.replace("\u200b", ""));
    });
    expect([stepped, tab.shown()]).toEqual([
      [
        ["Bazhen", "Bazhen"],
        ["(2) Bazhen", "(2) Bazhen"],
      ],
      "(2) Bazhen",
    ]);
  });

  it("opens only an http(s) link outside the app, with no way back to the page", () => {
    const win = page();
    const opened = vi.spyOn(win, "open").mockReturnValue(null);
    const host = browserHost(win);
    host.openExternal("https://example.com/a b");
    expect(() => host.openExternal("javascript:alert(1)")).toThrow(
      "only an http(s) link opens outside the app, not javascript:",
    );
    expect(() => host.openExternal("file:///etc/passwd")).toThrow("not file:");
    expect(opened.mock.calls).toEqual([
      ["https://example.com/a%20b", "_blank", "noopener,noreferrer"],
    ]);
  });

  it("notifies only once the person allows it, and a click brings the page up at the route", () => {
    const allowed = notifications("granted");
    const win = page(allowed.Notification);
    const routes: string[] = [];
    win.addEventListener("popstate", () => routes.push(win.location.pathname));
    browserHost(win).notify("Needs you", "Allow Bash?", "/needs/att_1");
    for (const shown of allowed.shown) shown.click();
    const denied = notifications("denied");
    browserHost(page(denied.Notification)).notify("Needs you", "", "/");
    expect([
      allowed.shown.map(({ title, body, closed }) => [title, body, closed]),
      routes,
      denied.shown,
    ]).toEqual([[["Needs you", "Allow Bash?", true]], ["/needs/att_1"], []]);
  });

  it("refuses to notify with a route that leaves the page", () => {
    const allowed = notifications("granted");
    const host = browserHost(page(allowed.Notification));
    const refused = ["//example.com/x", "/\\example.com/x", "https://example.com/x", "needs"].map(
      (route) => () => host.notify("Needs you", "", route),
    );
    for (const notify of refused)
      expect(notify).toThrow("a notification routes only to a path of this page");
    expect(allowed.shown).toEqual([]);
  });

  it("can notify only where the browser has notifications", () => {
    const bare = browserHost(page());
    const full = browserHost(page(notifications("default").Notification));
    expect([
      [...bare.capabilities].toSorted(),
      full.capabilities.has("notify"),
      bare.notifyPermission(),
    ]).toEqual([["badge", "copy", "download", "openExternal"], true, "unsupported"]);
  });

  it("can't notify on an iPhone or iPad, which shows no notification a page makes", () => {
    const allowed = notifications("granted");
    const win = page(allowed.Notification);
    vi.spyOn(win.navigator, "userAgent", "get").mockReturnValue(
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15",
    );
    const touches = vi.spyOn(win.navigator, "maxTouchPoints", "get").mockReturnValue(5);
    const iPad = browserHost(win);
    iPad.notify("Needs you", "", "/needs-you");
    touches.mockReturnValue(0);
    const mac = browserHost(win);
    expect([
      [iPad.capabilities.has("notify"), iPad.notifyPermission(), allowed.shown],
      [mac.capabilities.has("notify"), mac.notifyPermission()],
    ]).toEqual([
      [false, "unsupported", []],
      [true, "granted"],
    ]);
  });

  it("has the desktop app's computers only where the app gave the page a bridge, or is older", () => {
    const win = page();
    const agent = vi.spyOn(win.navigator, "userAgent", "get").mockReturnValue("Electron/45.8.2");
    const inOther = browserHost(win).computers;
    agent.mockReturnValue("Electron/45.8.2 BazhenComputers/1.1");
    const inOlder = browserHost(win).computers;
    Object.assign(win, { bazhenDesktop: fakeBridge(desktopComputers()).bridge });
    agent.mockReturnValue("Electron/45.8.2");
    const { computers } = browserHost(win);
    Reflect.deleteProperty(win, "bazhenDesktop");
    expect([inOther, inOlder, typeof computers]).toEqual([null, "older", "object"]);
  });

  it("copies a text, or one still to come, which it asks the browser for at once", async () => {
    const win = page();
    const asked: unknown[] = [];
    vi.stubGlobal(
      "ClipboardItem",
      class {
        readonly of: unknown;
        constructor(of: unknown) {
          this.of = of;
        }
      },
    );
    vi.spyOn(win.navigator.clipboard, "writeText").mockImplementation(
      async (text) => void asked.push(text),
    );
    vi.spyOn(win.navigator.clipboard, "write").mockImplementation(
      async (items) => void asked.push(...items),
    );
    const host = browserHost(win);
    const coming = Promise.resolve("later");
    const copies = [host.copy("now"), host.copy(coming)];
    const atOnce = [...asked];
    await Promise.all(copies);
    expect(atOnce).toEqual(["now", { of: { "text/plain": coming } }]);
  });

  it("tells each time the page comes in sight, not as it leaves it, until stopped", () => {
    const win = page();
    const state = vi.spyOn(win.document, "visibilityState", "get");
    let told = 0;
    const stop = browserHost(win).onShown(() => {
      told += 1;
    });
    const turn = (to: DocumentVisibilityState) => {
      state.mockReturnValue(to);
      win.document.dispatchEvent(new Event("visibilitychange"));
      return told;
    };
    const seen = [turn("hidden"), turn("visible"), turn("hidden"), turn("visible")];
    stop();
    expect([...seen, turn("visible")]).toEqual([0, 1, 1, 2, 2]);
  });

  it("says whether the page is shown, as the browser says it now", () => {
    const win = page();
    const host = browserHost(win);
    const state = vi.spyOn(win.document, "visibilityState", "get").mockReturnValue("visible");
    const shown = host.shown();
    state.mockReturnValue("hidden");
    expect([shown, host.shown()]).toEqual([true, false]);
  });

  it("saves a file through a link that downloads it", () => {
    const win = page();
    const clicked: string[] = [];
    vi.spyOn(win.HTMLAnchorElement.prototype, "click").mockImplementation(function (
      this: HTMLAnchorElement,
    ) {
      clicked.push(this.download, this.href.slice(0, 5), String(this.isConnected));
    });
    browserHost(win).download("log.txt", new Blob(["hello"]));
    expect([clicked, win.document.querySelectorAll("a").length]).toEqual([
      ["log.txt", "blob:", "true"],
      0,
    ]);
  });
});
