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

export function showingPass(bare: Bare, keys: Keys): Shown {
  /** Whether a key is kept here, as far as is known; asked once, before the first request. */
  let hasKey: Promise<boolean> | null = null;
  let held: Pass | null = null;
  /** The renewal under way: one at a time, which every request waits on. */
  let renewing: Promise<Pass | null> | null = null;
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
  ): Promise<{ id: string; res: Response } | null> {
    for (let left = 1; ; left--) {
      const asked = await post("/v1/pass/challenge");
      if (!asked.ok) return { id: "", res: asked };
      const id = ChallengeResponse.parse(await asked.json()).daemonId;
      const key = await find(id);
      if (key === null) return null;
      const proof = await key.proof(`${bare.origin}${path}`, asked.headers.get("dpop-nonce") ?? "");
      const res = await post(path, proof, init);
      // The nonce was too old by then, as where the device slept in between.
      if (left > 0 && (await refusedAs(res)) === "pass_expired") continue;
      return { id, res };
    }
  }

  async function renewed(): Promise<Pass | null> {
    const asked = await proving("/v1/pass", (id) => keys.of(id).catch(() => null));
    if (asked === null) return null;
    const { id, res } = asked;
    if (res.ok) {
      const { pass, expiresInMs } = PassResponse.parse(await res.json());
      const at = bare.now();
      doubted = false;
      return {
        pass,
        renewAt: at + Math.min(RENEW_AFTER_MS, expiresInMs),
        endsAt: at + expiresInMs,
      };
    }
    if ((await refusedAs(res)) === "unpaired") {
      why = "removed";
      await keys.forget(id);
      hasKey = keys.any();
    }
    return null;
  }

  const renew = () => {
    renewing ??= renewed()
      .then((next) => (held = next))
      .finally(() => {
        renewing = null;
      });
    return renewing;
  };

  /** The pass to show now; null where this browser has no key. */
  async function live(): Promise<Pass | null> {
    hasKey ??= keys.any();
    if (!(await hasKey)) return null;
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

  const pause = (ms: number) => new Promise<void>((resolve) => bare.setTimeout(resolve, ms));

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
    const made = await keys.make().catch((error: unknown) => {
      const message = error instanceof Error ? error.message : String(error);
      throw new ProblemError({ code: null, message, retryable: false });
    });
    const asked = await proving(PAIRING, () => Promise.resolve(made.key), init);
    if (asked === null) throw new Error("a key just made is there");
    if (asked.res.ok) {
      await made.keep(asked.id);
      hasKey = Promise.resolve(true);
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
    showsPass: () => held !== null,
    unpairedAs: () => why,
    async fetch(path, init) {
      if (path === PAIRING) return pairing(init);
      const shown = await live();
      const res = await send(path, init, shown);
      const refused = await refusedAs(res);
      if (refused === null) return res;
      if (shown === null) {
        return refused === "pass_expired" ? untilTheAppRenews(path, init, res) : res;
      }
      // It was refused before any route saw it, so a POST too can be sent again.
      const next = held !== null && held !== shown ? held : await renew();
      init?.signal?.throwIfAborted();
      const again = await send(path, init, next);
      if (next !== null && (await refusedAs(again)) === "unpaired") why = "here";
      return again;
    },
    socket(path, events) {
      let socket: Socket | null = null;
      let isClosed = false;
      const open = (pass: Pass | null) => {
        if (isClosed) return;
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
