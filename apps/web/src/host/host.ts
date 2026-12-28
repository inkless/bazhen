import { type DeviceStorage, deviceStorageOf, tabStorageOf } from "./device-storage.ts";

/** What a host can do that a screen may ask of it; a desktop shell lists what its bridge has. */
export type Capability =
  | "notify"
  | "badge"
  | "openExternal"
  | "copy"
  | "download"
  | "addComputer"
  | "manageComputers";

export type Os = "mac" | "windows" | "linux" | "other";

/** Which host the page runs in, and on what. */
export interface Platform {
  readonly host: "browser" | "desktop";
  readonly os: Os;
}

export type NotifyPermission = "granted" | "denied" | "default" | "unsupported";

/**
 * Everything that differs between a tab and the desktop app (docs/app-architecture.md §5). A
 * screen asks it through `useHost()`, and never reads `navigator` or the desktop bridge itself.
 */
export interface Host {
  readonly platform: Platform;
  readonly capabilities: ReadonlySet<Capability>;
  /** What the person chose on this device. */
  readonly storage: DeviceStorage;
  /** What this tab or window keeps for its next page. */
  readonly tabStorage: DeviceStorage;
  notifyPermission(): NotifyPermission;
  /** Whether the page is in sight now: a notification of what it shows would only repeat it. */
  shown(): boolean;
  /** Calls `listener` each time the page comes in sight; answers a function that stops it. */
  readonly onShown: (listener: () => void) => () => void;
  /**
   * Asks the person to let the page notify, answering what they chose. Call it from a click or a
   * key press: a browser refuses, or ignores, an ask that no gesture of the person's started.
   */
  askToNotify(): Promise<NotifyPermission>;
  /**
   * Shows a notification, if allowed; clicking it closes it and brings the page up at `route`, a
   * path of this page's origin. Any other route throws.
   */
  notify(title: string, body: string, route: string): void;
  /**
   * Names the computer the page is of, which the page's title then says first after the count; null
   * for one the person gave no name.
   */
  named(computer: string | null): void;
  /** Shows how many items need the person; 0 clears it. */
  badge(count: number): void;
  /** Opens an http(s) link outside the app; any other link throws. */
  openExternal(url: string): void;
  /**
   * Copies `text`, or one still to come, which the browser is asked for at once and is refused
   * for by an error: the clipboard then keeps what it had.
   */
  copy(text: string | Promise<string>): Promise<void>;
  /** Saves `blob` as a file named `name`. */
  download(name: string, blob: Blob): void;
  /** Has the desktop app ask for another computer to show; nothing where a host can't. */
  addComputer(): void;
  /** Has the desktop app open its page to move and remove them; nothing where a host can't. */
  manageComputers(): void;
}

/** The OS a platform string, as `navigator` gives one, names. */
export function osOf(platform: string): Os {
  if (/^mac|iphone|ipad/i.test(platform)) return "mac";
  if (/^win/i.test(platform)) return "windows";
  if (/linux|x11|cros/i.test(platform)) return "linux";
  return "other";
}

/** Whether a page with this user agent is in the desktop app's window, whose engine names itself. */
export const isDesktop = (userAgent: string) => /\bElectron\//.test(userAgent);

/**
 * Whether a page with this user agent is the desktop app's of the computer it runs on, which alone
 * may ask the app to add another computer: the app names itself so to no other computer's page.
 */
export const addsComputers = (userAgent: string) => /\bBazhenComputers\/1\b/.test(userAgent);
/** Whether that app has a page to manage them too, which one before 1.1 doesn't. */
export const managesComputers = (userAgent: string) => /\bBazhenComputers\/1\.1\b/.test(userAgent);
/** The addresses that have the desktop app open its pages for that. The app lets no such one go. */
const ADD_COMPUTER = "bazhen-app:add";
const MANAGE_COMPUTERS = "bazhen-app:manage";

type Notifications = typeof Notification;

/** How long a download's blob URL outlives its click, which some browsers read after. */
const DOWNLOAD_HOLD_MS = 10_000;

/**
 * The host of a page in a browser tab, or in the desktop window, which has no more yet, from what `win` gives it. Its badge counts on the title the
 * page had when the host was made.
 */
export function browserHost(win: Window & typeof globalThis = window): Host {
  const notifications: Notifications | undefined = (win as { Notification?: Notifications })
    .Notification;
  const clipboard: Clipboard | undefined = win.navigator.clipboard;
  const title = win.document.title;
  const says = { count: 0, computer: null as string | null };
  // The count first: the desktop app reads it from there.
  const retitle = () => {
    const named = says.computer === null ? title : `${says.computer} · ${title}`;
    win.document.title = says.count > 0 ? `(${says.count}) ${named}` : named;
  };
  const capabilities = new Set<Capability>(["badge", "openExternal", "download"]);
  if (notifications !== undefined) capabilities.add("notify");
  if (clipboard !== undefined) capabilities.add("copy");
  if (addsComputers(win.navigator.userAgent)) capabilities.add("addComputer");
  if (managesComputers(win.navigator.userAgent)) capabilities.add("manageComputers");

  const permission = (): NotifyPermission => notifications?.permission ?? "unsupported";
  const shown = () => win.document.visibilityState === "visible";
  const go = (route: string) => {
    win.history.pushState(null, "", route);
    win.dispatchEvent(new win.PopStateEvent("popstate"));
  };

  return {
    platform: {
      host: isDesktop(win.navigator.userAgent) ? "desktop" : "browser",
      os: osOf(win.navigator.platform),
    },
    capabilities,
    storage: deviceStorageOf(win),
    tabStorage: tabStorageOf(win),
    notifyPermission: permission,
    shown,
    onShown(listener) {
      const hear = () => {
        if (shown()) listener();
      };
      win.document.addEventListener("visibilitychange", hear);
      return () => win.document.removeEventListener("visibilitychange", hear);
    },
    askToNotify: async () =>
      notifications === undefined ? "unsupported" : notifications.requestPermission(),
    notify(heading, body, route) {
      if (
        !route.startsWith("/") ||
        new URL(route, win.location.href).origin !== win.location.origin
      ) {
        throw new Error(`a notification routes only to a path of this page, not ${route}`);
      }
      if (notifications === undefined || permission() !== "granted") return;
      const notified = new notifications(heading, { body });
      notified.addEventListener("click", () => {
        notified.close();
        win.focus();
        go(route);
      });
    },
    named(computer) {
      says.computer = computer;
      retitle();
    },
    badge(count) {
      says.count = count;
      retitle();
    },
    openExternal(url) {
      const link = new URL(url);
      if (link.protocol !== "http:" && link.protocol !== "https:") {
        throw new Error(`only an http(s) link opens outside the app, not ${link.protocol}`);
      }
      win.open(link.href, "_blank", "noopener,noreferrer");
    },
    copy: async (text) => {
      if (clipboard === undefined) throw new Error("this page can't reach the clipboard");
      if (typeof text === "string") await clipboard.writeText(text);
      else await clipboard.write([new win.ClipboardItem({ "text/plain": text })]);
    },
    addComputer() {
      if (capabilities.has("addComputer")) win.location.assign(ADD_COMPUTER);
    },
    manageComputers() {
      if (capabilities.has("manageComputers")) win.location.assign(MANAGE_COMPUTERS);
    },
    download(name, blob) {
      const href = win.URL.createObjectURL(blob);
      const link = win.document.createElement("a");
      link.href = href;
      link.download = name;
      win.document.body.append(link);
      link.click();
      link.remove();
      win.setTimeout(() => win.URL.revokeObjectURL(href), DOWNLOAD_HOLD_MS);
    },
  };
}
