import type { DesktopBridge, DesktopComputers, DesktopOpening } from "./desktop-bridge.ts";

/** The computers the desktop app shows, as it told this page last, and what the page may ask of it. */
export interface AppComputers extends Pick<
  DesktopBridge,
  "add" | "edit" | "giveUp" | "move" | "remove"
> {
  /** How they stand; null until the app told. */
  readonly current: () => DesktopComputers | null;
  /** The app's own version; null until it told, and in one from before it could. */
  readonly version: () => string | null;
  /** What the person asked for in the app's strip, until a screen takes it to open it. */
  readonly asked: () => DesktopOpening | null;
  readonly take: () => void;
  /** Calls `listener` at each change of these; answers a function that stops it. */
  readonly watch: (listener: () => void) => () => void;
}

/** The computers behind `bridge`, which is told to go on telling. */
export function appComputers(bridge: DesktopBridge): AppComputers {
  let now: DesktopComputers | null = null;
  let asked: DesktopOpening | null = null;
  let version: string | null = null;
  const listeners = new Set<() => void>();
  const news = () => {
    for (const listener of listeners) listener();
  };
  bridge.listen({
    computers(next) {
      now = next;
      news();
    },
    open(what) {
      asked = what;
      news();
    },
  });
  if (bridge.version >= 2) {
    const told = (said: string) => {
      version = said;
      news();
    };
    bridge.appVersion().then(told, () => undefined);
  }
  return {
    current: () => now,
    version: () => version,
    asked: () => asked,
    take() {
      asked = null;
      news();
    },
    watch(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    add: (destination, name) => bridge.add(destination, name),
    edit: (id, name, destination) => bridge.edit(id, name, destination),
    giveUp: () => bridge.giveUp(),
    move: (id, to) => bridge.move(id, to),
    remove: (id) => bridge.remove(id),
  };
}

/** What an app from before the bridge names itself to the page of its own computer, and no other. */
const OLDER = /\bBazhenComputers\/1\b/;

/** What `win` has of them: the app gives its bridge to the page of the computer it runs on alone. */
export function appComputersIn(win: Window): AppComputers | "older" | null {
  const { bazhenDesktop: bridge } = win;
  if (bridge !== undefined) return appComputers(bridge);
  return OLDER.test(win.navigator.userAgent) ? "older" : null;
}
