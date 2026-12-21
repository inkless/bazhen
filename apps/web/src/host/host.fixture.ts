import type { Host, NotifyPermission } from "./host.ts";

/** A notification a fake host was asked to show. */
export interface Notified {
  readonly title: string;
  readonly body: string;
  readonly route: string;
}

/**
 * A host with no browser behind it, for the tests and stories of what asks one: it records what it
 * is asked to show, and a test sets whether the page is shown and what the person allowed.
 */
export function fakeHost(permission: NotifyPermission = "granted") {
  const notified: Notified[] = [];
  const badges: number[] = [];
  const page = { shown: true, permission, asked: 0 };
  const host: Host = {
    platform: { host: "browser", os: "linux" },
    capabilities: new Set(["notify", "badge"]),
    notifyPermission: () => page.permission,
    askToNotify: () => {
      page.asked += 1;
      return Promise.resolve(page.permission);
    },
    shown: () => page.shown,
    notify: (title, body, route) => {
      if (page.permission === "granted") notified.push({ title, body, route });
    },
    badge: (count) => {
      badges.push(count);
    },
    openExternal: () => undefined,
    copy: () => Promise.resolve(),
    download: () => undefined,
  };
  return { host, notified, badges, page };
}
