import type {
  DesktopAnswer,
  DesktopBridge,
  DesktopComputer,
  DesktopComputers,
  DesktopHears,
} from "./desktop-bridge.ts";

export const desktopComputer = (
  id: string,
  more: Partial<DesktopComputer> = {},
): DesktopComputer => ({ id, name: `the ${id}`, destination: id, isAway: false, ...more });

export const desktopComputers = (...others: readonly DesktopComputer[]): DesktopComputers => ({
  home: { name: "PC", isNamed: true },
  others,
});

/** The version of the app behind a fake bridge. */
export const APP = "0.2.0";

/**
 * The desktop app's bridge with no app behind it: it records what it is asked, answers each add and
 * edit by `answer`, and moves and removes as the app does.
 */
export function fakeBridge(
  first: DesktopComputers,
  answer: (asked: readonly unknown[]) => DesktopAnswer | Promise<DesktopAnswer> = () => ({
    kind: "done",
  }),
) {
  const asked: (readonly unknown[])[] = [];
  let now = first;
  let hears: DesktopHears | undefined;
  /** Has the app tell how they stand from now on. */
  const tell = (next: DesktopComputers) => {
    now = next;
    hears?.computers(now);
  };
  const ask = (...what: readonly unknown[]) => {
    asked.push(what);
    return Promise.resolve(answer(what));
  };
  const bridge: DesktopBridge = {
    version: 2,
    appVersion: () => Promise.resolve(APP),
    listen(listener) {
      hears = listener;
      listener.computers(now);
    },
    add: (...said) => ask("add", ...said),
    edit: (...said) => ask("edit", ...said),
    giveUp() {
      asked.push(["give-up"]);
      return Promise.resolve();
    },
    move(id, to) {
      asked.push(["move", id, to]);
      const rest = now.others.filter((one) => one.id !== id);
      const moved = now.others.filter((one) => one.id === id);
      tell({ ...now, others: [...rest.slice(0, to), ...moved, ...rest.slice(to)] });
      return Promise.resolve();
    },
    remove(id) {
      asked.push(["remove", id]);
      tell({ ...now, others: now.others.filter((one) => one.id !== id) });
      return Promise.resolve();
    },
  };
  return {
    bridge,
    asked,
    tell,
    open: (what: Parameters<DesktopHears["open"]>[0]) => hears?.open(what),
  };
}
