/**
 * How the page shows the daemon that this browser is paired: with a pass, good for ten minutes, that
 * the browser's key gets it. A browser with no key asks for none, as on Bazhen's own computer.
 */
import { ChallengeResponse, ErrorResponse, PassResponse, parseJson } from "@bazhen/protocol/web";
import type { Socket, SocketEvents } from "./client.ts";
import { ProblemError } from "./http.ts";
import type { Key, Keys } from "./key.ts";
import { ANSWER_MS, type Company, openingMs } from "./reach.ts";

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
  clearTimeout(timer: number): void;
  visible(): boolean;
  onVisibility(listener: () => void): () => void;
  onOnline(listener: () => void): () => void;
  /** Hears what the page's sockets find out about their connections. */
  onNews: Company["onNews"];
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
/**
 * How long a try to get a pass may take before whoever waits is told that none came. The first gets
 * a second and each next one more, as a socket gets to open (`openingMs`).
 */
export const LAST_RENEWAL_MS = 4_000;
/** How many connections to one host a browser keeps for HTTP/1.1; over HTTP/2 it is one. */
const KEPT = 6;
/** How long requests stay on the connection they changed to, before another change. */
export const APART_MS = 10_000;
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
  /** Asks at once again for the pass that is being asked for; null while none is. */
  let anew: (() => void) | null = null;
  /** Whether a socket was refused with the pass held: a page isn't told why. */
  let doubted = false;
  let why: Unpaired = "new";
  /** How many tries to get a pass got no answer in time, since the last that did or a return. */
  let tries = 0;
  /** Whether requests go without credentials, which the daemon takes none of, and since when. */
  let isApart = false;
  let changedAt = -Infinity;
  /** When it looks whether to change again. */
  let nextLook: number | null = null;
  /** Whether a request was answered on the connection in use, since the change to it. */
  let answers = true;

  /** The reads that wait for an answer, each by what moves it to the other connection. */
  const waiting = new Set<AbortController>();

  async function sendOn(path: string, init: RequestInit): Promise<Response> {
    const on = isApart;
    const res = await bare.fetch(path, { ...init, credentials: on ? "omit" : "same-origin" });
    if (on === isApart) answers = true;
    return res;
  }

  const askAgain = () => {
    for (const read of waiting) read.abort();
  };

  /**
   * Has the browser look at `count` of its connections, as it finds a dead one only by a request:
   * an idle one of HTTP/1.1 goes with the request that is given up on it, and one of HTTP/2 is
   * dropped some ten seconds after one started. Given up once one answers, or after a second.
   * Through the cache all but one of them would wait for the first, as they ask for the same.
   */
  function look(count: number): void {
    const giveUp = new AbortController();
    const end = () => {
      bare.clearTimeout(timer);
      giveUp.abort();
    };
    const timer = bare.setTimeout(end, ANSWER_MS);
    for (let n = 0; n < count; n++) {
      sendOn("/v1/health", { cache: "no-store", signal: giveUp.signal }).then(end, () => undefined);
    }
  }

  /**
   * Sends requests on another connection from here on. Over HTTP/2 a browser puts them all on one,
   * and goes on with it for many seconds after it died. It keeps one of its own for requests without
   * credentials (https://fetch.spec.whatwg.org/#connections), so this changes between the two, and
   * again while a read waits and nothing answers: one begun before the network was back may hang for
   * half a minute, and the browser drops the dead one sooner.
   */
  function change(): void {
    changedAt = bare.now();
    if (nextLook !== null) bare.clearTimeout(nextLook);
    nextLook = bare.setTimeout(() => {
      nextLook = null;
      if (!answers && waiting.size > 0) change();
    }, APART_MS);
    // The one it leaves, or it would still be there, dead, at the next change.
    look(1);
    isApart = !isApart;
    // An absence may have ended those kept there too. These go first, so they get the dead ones.
    answers = false;
    look(KEPT);
    askAgain();
  }
  /** Changes unless it just did, as each of several sockets may tell of the same dead connection. */
  const leave = () => {
    if (bare.now() - changedAt >= APART_MS) change();
  };
  bare.onNews((news) => {
    if (news === "dead") leave();
    // The network is there now, but what was sent before may wait on a connection from before it.
    if (news === "opened" && !answers) askAgain();
  });

  /** Sends a request; a read that waits on a connection as it is left is asked again on the other. */
  async function request(path: string, init: RequestInit = {}): Promise<Response> {
    if ((init.method ?? "GET") !== "GET") return sendOn(path, init);
    for (;;) {
      const move = new AbortController();
      const signals = init.signal ? [init.signal, move.signal] : [move.signal];
      waiting.add(move);
      try {
        return await sendOn(path, { ...init, signal: AbortSignal.any(signals) });
      } catch (error) {
        if (!move.signal.aborted || init.signal?.aborted === true) throw error;
      } finally {
        waiting.delete(move);
      }
    }
  }

  const post = (path: string, proof?: string, init: RequestInit = {}) => {
    const headers = new Headers(init.headers);
    if (proof !== undefined) headers.set("dpop", proof);
    return request(path, { ...init, method: "POST", headers });
  };

  /** Asks `path` with a proof of the key `find` gives for the daemon that answers; null where none. */
  async function proving(
    path: string,
    find: (id: string) => Promise<Key | null>,
    init: RequestInit,
  ): Promise<{ id: string; key: Key | null; res: Response } | null> {
    for (let left = 1; ; left--) {
      const asked = await post("/v1/pass/challenge", undefined, { signal: init.signal ?? null });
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

  async function renewed(signal: AbortSignal): Promise<Renewed> {
    isUnread = false;
    const find = (id: string) =>
      inTime(() => keys.of(id)).catch(() => {
        isUnread = true;
        return null;
      });
    const asked = await proving("/v1/pass", find, { signal });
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
    if (other !== null && other.name !== key.name) return renewed(signal);
    why = "removed";
    isStranger = true;
    return hasNone();
  }

  /**
   * Gets a pass, asking again where no answer comes in time: a connection that died while the page
   * was away takes a request and says nothing. Rejects once the longest try got none either.
   */
  async function inTries(): Promise<Renewed> {
    for (;;) {
      const giveUp = new AbortController();
      const limit = openingMs(tries);
      let isAnew = false;
      const timer = bare.setTimeout(() => giveUp.abort(), limit);
      anew = () => {
        isAnew = true;
        giveUp.abort();
      };
      try {
        const got = await renewed(giveUp.signal);
        tries = 0;
        return got;
      } catch (error) {
        if (!giveUp.signal.aborted) throw error;
        tries = isAnew ? 0 : tries + 1;
        leave();
        if (!isAnew && limit >= LAST_RENEWAL_MS) throw error;
      } finally {
        anew = null;
        bare.clearTimeout(timer);
      }
    }
  }

  const renew = () => {
    renewing ??= inTries().finally(() => {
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
    if (pass === null) return request(path, init);
    const headers = new Headers(init?.headers);
    headers.set("authorization", `Bearer ${pass.pass}`);
    return request(path, { ...init, headers });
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
    const asked = await proving(PAIRING, () => Promise.resolve(made.key), init ?? {});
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

  // As the page comes back into sight or online, so that its sockets and the first click there
  // needn't wait. What is being asked for then may be from before the network was back.
  const back = () => {
    if (!bare.visible()) return;
    tries = 0;
    if (anew !== null) anew();
    else if (held !== null) void live().catch(() => undefined);
  };
  bare.onVisibility(back);
  bare.onOnline(back);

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
            doubted ||= !opened && !isClosed && pass === held;
            events.close(code);
          },
        };
        events.begin();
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
