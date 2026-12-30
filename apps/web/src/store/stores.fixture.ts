import type { Unpaired } from "../client/pass.ts";
import {
  type GoneReason,
  PairResponse,
  type PresetDefinition,
  type ViewBody,
  type ViewOp,
} from "@bazhen/protocol/web";
import { themeStore } from "@bazhen/web-ui/theme.ts";
import type { Client, ReadOptions, ViewFrame, ViewRequest } from "../client/client.ts";
import { readFile } from "../client/http.ts";
import { createChanges } from "./changes.ts";
import { createCloseTimes } from "./close-times.ts";
import { createComments } from "./comments.ts";
import type { KeptStorage } from "./kept.ts";
import { createPageAnswers } from "./page-answers.ts";
import { createPageLayout } from "./page-layout.ts";
import { createPageSends } from "./page-sends.ts";
import { createConnection } from "./connection.ts";
import { createDock } from "./dock.ts";
import { createDrafts } from "./drafts.ts";
import type { Stores } from "./hooks.ts";
import { createNotebookView } from "./notebook-view.ts";
import { createPanels } from "./panels.ts";
import { presetsAnswer } from "./presets.fixture.ts";
import { createPresets } from "./presets.ts";
import { createSends } from "./sends.ts";
import { createShellTries } from "./shell-tries.ts";
import { createThemeChoice } from "./theme.ts";
import { createViewStores } from "./views.ts";

/** What a fake client was asked: a view opened or closed, a path read, an action posted, a ticket, or a pairing. */
export type Sent =
  | ({ type: "open" } & ViewRequest)
  | { type: "close"; sub: number }
  | { type: "get" | "file"; path: string }
  | { type: "act"; path: string; body: object; key: string }
  | { type: "ticket"; address: string }
  | { type: "health" }
  | { type: "pair"; body: object };

/** What a fake client answers a view's open with: its body, or why it's gone. */
export type Served = { readonly body: ViewBody } | { readonly gone: GoneReason };

/** How a fake client answers each view it's asked to open; `undefined` leaves the view loading. */
export type Serve = (request: ViewRequest) => Served | undefined;

function listen<T>(set: Set<T>) {
  return (listener: T) => {
    set.add(listener);
    return () => {
      set.delete(listener);
    };
  };
}

/** Tells each of `listeners`, as the client would. */
const say = (listeners: Set<() => void>) => () => {
  for (const listener of listeners) listener();
};

/**
 * Stores over a client with no daemon, for the tests and stories of what sits above them: the
 * client records what it's asked, and hands its listeners the frames a test makes. A read or an
 * action answers what `reply` makes of its path, once it settles if that's a promise. With `serve`, each
 * view opened is answered as the daemon would, after the open: a story can make no frames.
 * `startsUp` false makes a client whose socket hasn't opened yet as the stores are made. `presets` are
 * those read already; null for none read yet.
 */
export function fakeStores(
  reply: (path: string) => unknown = () => ({ eventIds: [] }),
  serve?: Serve,
  startsUp = true,
  presets: readonly PresetDefinition[] | null = [],
) {
  const sent: Sent[] = [];
  /** What each read was asked with, in order, for a test to see it abort. */
  const reads: (ReadOptions | undefined)[] = [];
  /** How often the socket was to be tried at once. */
  const tried = { count: 0 };
  const frames = new Set<(frame: ViewFrame) => void>();
  const ups = new Set<() => void>();
  const downs = new Set<() => void>();
  const unpaireds = new Set<(why: Unpaired) => void>();
  const paireds = new Set<() => void>();
  const builds = new Set<(another: boolean) => void>();
  const newPages = new Set<(build: string | null) => void>();
  const checkeds = new Set<() => void>();
  const serveds = new Set<(address: string) => void>();
  const computers = new Set<(name: string | null) => void>();
  let keys = 0;
  const client: Client = {
    get: (path, schema, options) => {
      sent.push({ type: "get", path });
      reads.push(options);
      return Promise.resolve()
        .then(() => reply(path))
        .then((made) => schema.parse(made));
    },
    file: (path, most, options) => {
      sent.push({ type: "file", path });
      reads.push(options);
      return Promise.resolve()
        .then(() => reply(path))
        .then((made) => readFile(new Response(made instanceof Blob ? made : String(made)), most));
    },
    act: (path, body, key, schema) => {
      sent.push({ type: "act", path, body, key });
      return Promise.resolve()
        .then(() => reply(path))
        .then((made) => schema.parse(made));
    },
    ticket: (address) => {
      sent.push({ type: "ticket", address });
      return Promise.resolve("a-ticket");
    },
    pair: async (body) => {
      sent.push({ type: "pair", body });
      PairResponse.parse(await reply("/v1/pairing"));
      say(paireds)();
    },
    newKey: () => `key-${++keys}`,
    open: (request) => {
      sent.push({ type: "open", ...request });
      const served = serve?.(request);
      if (served === undefined) return;
      const { sub, gen } = request;
      queueMicrotask(() =>
        tell(
          "body" in served
            ? { type: "view", sub, gen, at: 1, body: served.body }
            : { type: "gone", sub, gen, reason: served.gone },
        ),
      );
    },
    close: (sub) => sent.push({ type: "close", sub }),
    onFrame: listen(frames),
    onUp: listen(ups),
    onDown: listen(downs),
    onUnpaired: listen(unpaireds),
    onPaired: listen(paireds),
    onAnotherBuild: listen(builds),
    onNewPage: listen(newPages),
    onChecked: listen(checkeds),
    onServed: listen(serveds),
    onComputer: listen(computers),
    askHealth: () => sent.push({ type: "health" }),
    tryNow: () => {
      tried.count += 1;
    },
    isUp: () => startsUp,
    start: () => undefined,
    stop: () => undefined,
  };
  /** The latest open of `sub`. */
  const opened = (sub: number) => {
    const open = sent.findLast((s) => s.type === "open" && s.sub === sub);
    if (open?.type !== "open") throw new Error(`no open of ${sub}`);
    return open;
  };
  /** The `sub` of the latest open of `view`. */
  const subOf = (view: string) => {
    const open = sent.findLast((s) => s.type === "open" && s.view === view);
    if (open?.type !== "open") throw new Error(`no open of ${view}`);
    return open.sub;
  };
  const tell = (frame: ViewFrame) => {
    for (const listener of frames) listener(frame);
  };
  const logged: string[] = [];
  const details: unknown[] = [];
  const log = (message: string, detail?: unknown) => {
    logged.push(message);
    details.push(detail);
  };
  const views = createViewStores(client, {
    setTimeout: (run, ms) => globalThis.setTimeout(run, ms),
    clearTimeout: (timer) => globalThis.clearTimeout(timer),
    log,
  });
  const connection = createConnection(client);
  const stored = new Map<string, string>();
  /** What the tab stores for its next page, and whether it has no room for any. */
  const tab = new Map<string, string>();
  const tabIsFull = { now: false };
  /** What the page draws its theme on: a light device's, which keeps nothing. */
  const page = themeStore({
    storage: { read: () => null, write: () => undefined },
    root: { dataset: {} },
    matchMedia: () => ({ matches: false, addEventListener: () => undefined }),
    events: { addEventListener: () => undefined },
  });
  const device: KeptStorage = {
    read: (key) => stored.get(key) ?? null,
    write: (key, value) => {
      if (value === null) stored.delete(key);
      else stored.set(key, value);
    },
  };
  const stores: Stores = {
    client,
    views,
    connection,
    presets: createPresets(
      client,
      presets === null ? undefined : { status: "ready", ...presetsAnswer(presets) },
    ),
    closeTimes: createCloseTimes(),
    shellTries: createShellTries(),
    dock: createDock(),
    panels: createPanels({ read: () => null, write: () => undefined }),
    notebookView: createNotebookView({ read: () => null, write: () => undefined }),
    pageLayout: createPageLayout(),
    changes: createChanges(client),
    sends: createSends(),
    comments: createComments(device, { addEventListener: () => undefined }, client),
    pageAnswers: createPageAnswers(device, { addEventListener: () => undefined }, client),
    pageSends: createPageSends(() => client.newKey()),
    drafts: createDrafts(client, (run, ms) => void globalThis.setTimeout(run, ms), {
      storage: {
        read: (key) => tab.get(key) ?? null,
        write: (key, value) => {
          if (value === null || tabIsFull.now) tab.delete(key);
          else tab.set(key, value);
        },
      },
      onLeave: () => undefined,
    }),
    theme: createThemeChoice(client, page, log),
    log,
  };

  return {
    client,
    stores,
    sent,
    reads,
    tried,
    tabIsFull,
    logged,
    details,
    opened,
    subOf,
    tell,
    /** Sends `body` whole for `sub`'s latest open. */
    gone: (sub: number, reason: GoneReason) =>
      tell({ type: "gone", sub, gen: opened(sub).gen, reason }),
    view: (sub: number, body: ViewBody, at = 1) =>
      tell({ type: "view", sub, gen: opened(sub).gen, at, body }),
    /** The socket opens again and the daemon's health has answered, as the client tells. */
    up: () => {
      say(ups)();
      say(checkeds)();
    },
    /** The socket opens again, and the daemon's health is still to come. */
    open: say(ups),
    /** The daemon's health came, or was waited for long enough. */
    checked: say(checkeds),
    /** The daemon's health names `build` as the one it serves, another than the page's, or none. */
    newPage: (build: string | null) => {
      for (const listener of newPages) listener(build);
    },
    /** The socket drops, as the client tells. */
    down: say(downs),
    /** The daemon refuses this browser, as the client tells. */
    unpair: (why: Unpaired = "new") => {
      for (const listener of unpaireds) listener(why);
    },
    /** This browser was just paired, as the client tells. */
    pair: say(paireds),
    /** The daemon's health answers, from `another` build than the page's or its own, as the client tells. */
    anotherBuild: (another: boolean) => {
      for (const listener of builds) listener(another);
    },
    /** The daemon's health says where it serves the app, as the client tells. */
    served: (address: string) => {
      for (const listener of serveds) listener(address);
    },
    /** The daemon's health says what the person calls its computer, as the client tells. */
    computer: (name: string | null) => {
      for (const listener of computers) listener(name);
    },
    /** Sends `ops` for `sub`'s latest open. */
    changes: (sub: number, ops: ViewOp[]) =>
      tell({ type: "changes", sub, gen: opened(sub).gen, at: 2, ops }),
  };
}
