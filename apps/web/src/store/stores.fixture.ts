import type { ViewBody, ViewOp } from "@bazhen/protocol/web";
import type { Client, ViewFrame, ViewRequest } from "../client/client.ts";
import type { Stores } from "./hooks.ts";
import { createViewStores } from "./views.ts";

/** What a fake client was asked: a view opened or closed, or an action posted. */
export type Sent =
  | ({ type: "open" } & ViewRequest)
  | { type: "close"; sub: number }
  | { type: "act"; path: string; body: object; key: string };

function listen<T>(set: Set<T>) {
  return (listener: T) => {
    set.add(listener);
    return () => {
      set.delete(listener);
    };
  };
}

/**
 * Stores over a client with no daemon, for the tests of what sits above them: the client records
 * what it's asked, and hands its listeners the frames a test makes. An action answers what
 * `reply` makes of its path, once it settles if that's a promise.
 */
export function fakeStores(reply: (path: string) => unknown = () => ({ eventIds: [] })) {
  const sent: Sent[] = [];
  const frames = new Set<(frame: ViewFrame) => void>();
  const ups = new Set<() => void>();
  const downs = new Set<() => void>();
  let keys = 0;
  const client: Client = {
    get: () => Promise.reject(new Error("the fake client reads nothing")),
    act: (path, body, key, schema) => {
      sent.push({ type: "act", path, body, key });
      return Promise.resolve()
        .then(() => reply(path))
        .then((made) => schema.parse(made));
    },
    newKey: () => `key-${++keys}`,
    open: (request) => sent.push({ type: "open", ...request }),
    close: (sub) => sent.push({ type: "close", sub }),
    onFrame: listen(frames),
    onUp: listen(ups),
    onDown: listen(downs),
    onUnpaired: () => () => undefined,
    onAnotherBuild: () => () => undefined,
    isUp: () => true,
    start: () => undefined,
    stop: () => undefined,
  };
  /** The latest open of `sub`. */
  const opened = (sub: number) => {
    const open = sent.findLast((s) => s.type === "open" && s.sub === sub);
    if (open?.type !== "open") throw new Error(`no open of ${sub}`);
    return open;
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
  const stores: Stores = { client, views, log };
  return {
    client,
    stores,
    sent,
    logged,
    details,
    opened,
    tell,
    /** Sends `body` whole for `sub`'s latest open. */
    view: (sub: number, body: ViewBody) =>
      tell({ type: "view", sub, gen: opened(sub).gen, at: 1, body }),
    /** Sends `ops` for `sub`'s latest open. */
    changes: (sub: number, ops: ViewOp[]) =>
      tell({ type: "changes", sub, gen: opened(sub).gen, at: 2, ops }),
  };
}
