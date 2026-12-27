/**
 * How the page shows the daemon that this browser is paired: with a pass, good for ten minutes, that
 * the browser's key gets it. A browser with no key asks for none, as on Bazhen's own computer.
 */
import { ChallengeResponse, ErrorResponse, PassResponse, parseJson } from "@bazhen/protocol/web";
import type { Socket, SocketEvents } from "./client.ts";
import { ProblemError } from "./http.ts";
import type { Key, Keys } from "./key.ts";

/**
 * Why the daemon refuses this browser: it never paired, as far as this page knows; its pairing was
 * removed or ran out unused; or it was paired on Bazhen's own computer, and isn't there.
 */
export type Unpaired = "new" | "removed" | "here";

/** What the page asks the daemon with, before any pass is on it. */
export interface Bare {
  /** This page's address, which the daemon gives a pass for. */
  readonly origin: string;
  fetch(path: string, init?: RequestInit): Promise<Response>;
  /** Opens a WebSocket to `path`, asking for one of `protocols`. */
  socket(path: string, events: SocketEvents, protocols: string[]): Socket;
  now(): number;
  setTimeout(run: () => void, ms: number): number;
  visible(): boolean;
  onVisibility(listener: () => void): () => void;
}

/** The same, showing this browser's pass wherever it has one. */
export interface Shown {
  fetch(path: string, init?: RequestInit): Promise<Response>;
  socket(path: string, events: SocketEvents): Socket;
  /** Whether requests show a pass. */
  showsPass(): boolean;
  /** Why the daemon refuses this browser, once it does. */
  unpairedAs(): Unpaired;
}

/** How old a pass gets before the next use asks for another, while it is still good. */
export const RENEW_AFTER_MS = 8 * 60 * 1000;
/**
 * How long to wait before each repeat of a request whose pass the daemon doesn't take, on a page
 * with no key: the desktop app puts its own on, and gets another as it is told so.
 */
export const APP_RENEWS_MS = [200, 500, 1500] as const;
/** How long to wait before each new try to read a key that the browser failed to. */
export const READ_AGAIN_MS = [200, 1000] as const;
/** How long the browser may take to say what it keeps, before it counts as failing to. */
export const STORAGE_MS = 2_000;
/** The code a socket is closed with that never opened. */
const NEVER_OPENED = 1006;

const PAIRING = "/v1/pairing";

/** The daemon's code for refusing a request, where it is one that a pass may mend. */
async function refusedAs(res: Response): Promise<"unpaired" | "pass_expired" | null> {
  if (res.status !== 401) return null;
  const said = ErrorResponse.safeParse(parseJson(await res.clone().text()));
  const code = said.success ? said.data.error : null;
  return code === "unpaired" || code === "pass_expired" ? code : null;
}

interface Pass {
  readonly pass: string;
  readonly renewAt: number;
  readonly endsAt: number;
}

/** What asking for a pass came to: one, none as there is no key, or the answer that gave none. */
type Renewed = Pass | Response | null;

export function showingPass(bare: Bare, keys: Keys): Shown {
  /** Whether a key is kept here, for any daemon; null while that isn't known. */
  let hasKey: boolean | null = null;
  /** Whether this daemon was found to have no key here, though another has. */
  let isStranger = false;
  /** Whether the browser failed to say what it keeps, as last asked. */
  let isUnread = false;
  /** Whether it has yet to say, long after it was asked. */
  let hangs = false;
  let held: Pass | null = null;
  let shows = false;
  /** The renewal under way: one at a time, which every request waits on. */
  let renewing: Promise<Renewed> | null = null;
  /** Whether a socket was refused since the pass was given: a page isn't told why. */
  let doubted = false;
  let why: Unpaired = "new";

  const post = (path: string, proof?: string, init: RequestInit = {}) => {
    const headers = new Headers(init.headers);
    if (proof !== undefined) headers.set("dpop", proof);
    return bare.fetch(path, { ...init, method: "POST", headers });
  };

  /** Asks `path` with a proof of the key `find` gives for the daemon that answers; null where none. */
  async function proving(
    path: string,
    find: (id: string) => Promise<Key | null>,
    init?: RequestInit,
  ): Promise<{ id: string; key: Key | null; res: Response } | null> {
    for (let left = 1; ; left--) {
      const asked = await post("/v1/pass/challenge");
      if (!asked.ok) return { id: "", key: null, res: asked };
      const id = ChallengeResponse.parse(await asked.json()).daemonId;
      const key = await find(id);
      if (key === null) return null;
      const proof = await key.proof(`${bare.origin}${path}`, asked.headers.get("dpop-nonce") ?? "");
      const res = await post(path, proof, init);
      // The nonce was too old by then, as where the device slept in between.
      if (left > 0 && (await refusedAs(res)) === "pass_expired") continue;
      return { id, key, res };
    }
  }

  const pause = (ms: number) => new Promise<void>((resolve) => bare.setTimeout(resolve, ms));

  /** What the browser's storage says; rejects where it doesn't in time, and at once while it hangs. */
  function inTime<T>(ask: () => Promise<T>): Promise<T> {
    if (hangs) return Promise.reject(new Error("the browser's storage doesn't answer"));
    let isDone = false;
    const asked = ask().finally(() => {
      isDone = true;
      hangs = false;
    });
    const late = pause(STORAGE_MS).then(() => {
      hangs = !isDone;
      throw new Error("the browser's storage doesn't answer");
    });
    return Promise.race([asked, late]);
  }

  const hasNone = () => {
    held = null;
    shows = false;
    return null;
  };

  async function renewed(): Promise<Renewed> {
    isUnread = false;
    const asked = await proving("/v1/pass", (id) =>
      inTime(() => keys.of(id)).catch(() => {
        isUnread = true;
        return null;
      }),
    );
    if (asked === null) {
      // One that can't be read just now may be there all the same.
      if (isUnread && held !== null) return held;
      isStranger = !isUnread;
      return hasNone();
    }
    const { id, key, res } = asked;
    if (res.ok) {
      const { pass, expiresInMs } = PassResponse.parse(await res.json());
      const at = bare.now();
      doubted = false;
      shows = true;
      held = {
        pass,
        renewAt: at + Math.min(RENEW_AFTER_MS, expiresInMs),
        endsAt: at + expiresInMs,
      };
      return held;
    }
    if (key === null || (await refusedAs(res)) !== "unpaired") return res;
    hasKey = null;
    await keys.forget(id, key).catch(() => undefined);
    // Another tab may have paired meanwhile.
    const other = await inTime(() => keys.of(id)).catch(() => null);
    if (other !== null && other.name !== key.name) return renewed();
    why = "removed";
    isStranger = true;
    return hasNone();
  }

  const renew = () => {
    renewing ??= renewed().finally(() => {
      renewing = null;
    });
    return renewing;
  };

  /** The pass to show now; null where this browser has no key for this daemon. */
  async function live(): Promise<Renewed> {
    try {
      hasKey ??= await inTime(() => keys.any());
    } catch {
      isUnread = true;
      // A browser that keeps nothing needs no pass on Bazhen's own computer. Asked again next time.
      return null;
    }
    if (!hasKey || isStranger) return null;
    const now = bare.now();
    if (held === null || now >= held.endsAt) return renew();
    if (now >= held.renewAt) void renew().catch(() => undefined);
    return held;
  }

  const send = (path: string, init: RequestInit | undefined, pass: Pass | null) => {
    if (pass === null) return bare.fetch(path, init);
    const headers = new Headers(init?.headers);
    headers.set("authorization", `Bearer ${pass.pass}`);
    return bare.fetch(path, { ...init, headers });
  };

  /**
   * Looks for a key anew, once a request without one was refused: another tab may have paired since,
   * or another daemon answer here now. Where the browser can't say, it is asked again for a moment,
   * as nobody is to pair again for that.
   */
  async function lookAgain(): Promise<Renewed> {
    for (const ms of [...READ_AGAIN_MS, null]) {
      hasKey = null;
      isStranger = false;
      isUnread = false;
      const found = await live();
      if (found !== null || !isUnread || ms === null) return found;
      await pause(ms);
    }
    return null;
  }

  /** Asks again without a key, while the desktop app gets the pass it puts on. */
  async function untilTheAppRenews(path: string, init: RequestInit | undefined, first: Response) {
    let res = first;
    for (const ms of APP_RENEWS_MS) {
      await pause(ms);
      init?.signal?.throwIfAborted();
      res = await send(path, init, null);
      if ((await refusedAs(res)) !== "pass_expired") break;
    }
    return res;
  }

  /** Pairs with a new key, which counts from the daemon's yes on. */
  async function pairing(init: RequestInit | undefined): Promise<Response> {
    const made = await keys.create().catch((error: unknown) => {
      const message = error instanceof Error ? error.message : String(error);
      throw new ProblemError({ code: null, message, retryable: false });
    });
    const asked = await proving(PAIRING, () => Promise.resolve(made.key), init);
    if (asked === null) throw new Error("a key just made is there");
    if (asked.res.ok) {
      await made.keep(asked.id);
      hasKey = true;
      isStranger = false;
      held = null;
      why = "new";
    }
    return asked.res;
  }

  // As the page comes back into sight, so that the first click there needn't wait.
  bare.onVisibility(() => {
    if (bare.visible() && held !== null) void live().catch(() => undefined);
  });

  return {
    showsPass: () => shows,
    unpairedAs: () => why,
    async fetch(path, init) {
      if (path === PAIRING) return pairing(init);
      const shown = await live();
      // Never a request with no pass where a key should have got one: that says it is unpaired.
      if (shown instanceof Response) return shown.clone();
      const res = await send(path, init, shown);
      const refused = await refusedAs(res);
      if (refused === null) return res;
      if (shown === null && refused === "pass_expired") return untilTheAppRenews(path, init, res);
      let next: Renewed;
      if (shown === null) {
        next = await lookAgain();
        if (next === null) return res;
      } else {
        if (held === shown) held = null;
        next = held ?? (await renew());
      }
      if (next instanceof Response) return next.clone();
      init?.signal?.throwIfAborted();
      // It was refused before any route saw it, so a POST too can be sent again.
      const again = await send(path, init, next);
      if (next !== null && (await refusedAs(again)) === "unpaired") why = "here";
      return again;
    },
    socket(path, events) {
      let socket: Socket | null = null;
      let isClosed = false;
      const open = (pass: Renewed) => {
        if (isClosed) return;
        if (pass instanceof Response) {
          events.close(NEVER_OPENED);
          return;
        }
        let opened = false;
        const protocols = pass === null ? [] : ["bazhen", `bazhen.pass.${pass.pass}`];
        const told = {
          ...events,
          open() {
            opened = true;
            events.open();
          },
          close(code: number) {
            doubted ||= !opened;
            events.close(code);
          },
        };
        socket = bare.socket(path, told, protocols);
      };
      const pass = doubted && held !== null ? renew() : live();
      pass.then(open, () => {
        if (!isClosed) events.close(NEVER_OPENED);
      });
      return {
        send: (data) => socket?.send(data),
        close() {
          isClosed = true;
          socket?.close();
        },
      };
    },
  };
}
