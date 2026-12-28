import type { Host, NotifyPermission } from "./host.ts";

/** A notification a fake host was asked to show. */
export interface Notified {
  readonly title: string;
  readonly body: string;
  readonly route: string;
}

/**
 * A host with no browser behind it, for the tests and stories of what asks one: it records what it
 * is asked to show, to copy, to open and to keep, and a test sets whether the page is shown and what the
 * person allowed.
 */
export function fakeHost(
  permission: NotifyPermission = "granted",
  where: Host["platform"]["host"] = "browser",
) {
  const notified: Notified[] = [];
  const badges: number[] = [];
  const names: (string | null)[] = [];
  const copied: (string | Promise<string>)[] = [];
  const opened: string[] = [];
  const stored = new Map<string, string>();
  const page = { shown: true, permission, asked: 0 };
  const onShown = new Set<() => void>();
  /** The page comes in sight again. */
  const show = () => {
    page.shown = true;
    for (const listener of onShown) listener();
  };
  const host: Host = {
    platform: { host: where, os: "linux" },
    capabilities: new Set(["notify", "badge", "copy"]),
    storage: {
      read: (key) => stored.get(key) ?? null,
      write: (key, value) => {
        if (value === null) stored.delete(key);
        else stored.set(key, value);
      },
    },
    tabStorage: { read: () => null, write: () => undefined },
    notifyPermission: () => page.permission,
    askToNotify: () => {
      page.asked += 1;
      return Promise.resolve(page.permission);
    },
    shown: () => page.shown,
    onShown: (listener) => {
      onShown.add(listener);
      return () => {
        onShown.delete(listener);
      };
    },
    notify: (title, body, route) => {
      if (page.permission === "granted") notified.push({ title, body, route });
    },
    named: (computer) => {
      names.push(computer);
    },
    badge: (count) => {
      badges.push(count);
    },
    openExternal: (url) => {
      opened.push(url);
    },
    copy: (text) => {
      copied.push(text);
      return Promise.resolve();
    },
    download: () => undefined,
    addComputer: () => undefined,
    manageComputers: () => undefined,
  };
  return { host, notified, badges, names, copied, opened, stored, page, show };
}
