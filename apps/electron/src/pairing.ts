import { type IncomingMessage, type RequestOptions, request } from "node:http";

/** The window's cookies for the page's API. */
export interface Jar {
  /** Them as a `Cookie` header. */
  read(page: string): Promise<string>;
  /** Keeps the one a `Set-Cookie` header sets. */
  keep(page: string, setCookie: string): Promise<void>;
}

/** How long a daemon has to answer. */
const PATIENCE_MS = 5_000;
/** The least time between two pairings, so a page refused all the same doesn't have the app pair on and on. */
export const PAUSE_MS = 30_000;
/** How often the pairing is looked at with no reason to: a computer that slept a day lost it. */
export const CHECK_EVERY_MS = 10 * 60_000;

/**
 * Keeps the window paired with the Bazhen on `socket`, which pairs whoever may ask there. The page
 * can't: it gets the cookie, as it would by a code, and never reaches the socket.
 */
export function pairing(socket: string, jar: Jar, now: () => number) {
  let checked: { page: string; at: number } | null = null;
  let pairedAt = -Infinity;

  const pair = async (page: string) => {
    const pauseEnds = pairedAt + PAUSE_MS;
    if (now() < pauseEnds) {
      // The page may not ask its API again until it is let in.
      checked = { page, at: pauseEnds - CHECK_EVERY_MS };
      return;
    }
    pairedAt = now();
    const answer = await ask({
      socketPath: socket,
      method: "POST",
      path: "/v1/pairing/desktop",
      headers: { host: "localhost" },
    });
    // An older Bazhen has no such route, so its page asks for a code.
    if (answer.statusCode === 200) await keep(page, answer);
  };
  const keep = async (page: string, answer: IncomingMessage) => {
    for (const cookie of answer.headers["set-cookie"] ?? []) await jar.keep(page, cookie);
  };
  /** Pairs. A failure leaves the page to ask for a code. */
  const tryToPair = (page: string) =>
    pair(page).catch((error: unknown) => {
      console.error(`bazhen: the window wasn't paired: ${String(error)}`);
    });
  return {
    /** Pairs where the page at `page` would be asked to, before it is opened and now and then after. */
    async check(page: string): Promise<void> {
      if (checked?.page === page && now() - checked.at < CHECK_EVERY_MS) return;
      checked = { page, at: now() };
      try {
        // Only a paired device is shown the devices, also where nothing else needs a pairing.
        const answer = await ask(new URL("/v1/devices", page), {
          headers: { cookie: await jar.read(page) },
        });
        await keep(page, answer);
        if (answer.statusCode !== 401 && answer.statusCode !== 403) return;
      } catch {
        return;
      }
      await tryToPair(page);
    },
    /** The page was refused as unpaired. */
    refused: tryToPair,
  };
}

function ask(where: RequestOptions | URL, options: RequestOptions = {}): Promise<IncomingMessage> {
  const how = { agent: false, signal: AbortSignal.timeout(PATIENCE_MS), ...options };
  return new Promise((resolve, reject) => {
    const asked = where instanceof URL ? request(where, how) : request({ ...how, ...where });
    asked.on("error", reject);
    asked.on("response", (answer) => {
      answer.on("error", reject);
      answer.resume();
      resolve(answer);
    });
    asked.end();
  });
}

/** A cookie as Electron's session takes it. */
export interface Cookie {
  readonly url: string;
  readonly name: string;
  readonly value: string;
  readonly path: string;
  readonly httpOnly: true;
  readonly sameSite: "strict";
  /** In seconds since the epoch. */
  readonly expirationDate: number;
}

/** The cookie `setCookie` sets at `page`, at `now` in milliseconds, or null if it isn't a pairing's. */
export function cookieOf(page: string, setCookie: string, now: number): Cookie | null {
  const [, name, value, attributes] = /^([^=;]+)=([^;]+);(.*)$/.exec(setCookie) ?? [];
  const age = /(?:^|;)\s*Max-Age=(\d+)/i.exec(attributes ?? "")?.[1];
  if (name === undefined || value === undefined || age === undefined) return null;
  return {
    url: apiOf(page),
    name,
    value,
    path: "/v1",
    httpOnly: true,
    sameSite: "strict",
    expirationDate: Math.floor(now / 1000) + Number(age),
  };
}

/** The address whose cookies are the API's. */
export const apiOf = (page: string) => `${page}/v1`;

/** Whether `url`, answered with `status`, is the API of the page at `origin` refusing it as unpaired. */
export function isRefusal(url: string, status: number, origin: string): boolean {
  const { origin: at, pathname } = new URL(url);
  return status === 401 && at === origin && pathname.startsWith("/v1/");
}
