import { request } from "node:http";
import { text } from "node:stream/consumers";

/** How long a daemon has to answer. */
const PATIENCE_MS = 5_000;
/** How old a pass gets before the next takes its place: the daemon takes one for ten minutes. */
export const RENEW_AFTER_MS = 8 * 60_000;
/** The least time between two asks, for a page that is refused all the same. */
export const PAUSE_MS = 1_000;

/**
 * Keeps a pass for the window at hand, from the Bazhen on what `socket` gives, which gives one to whoever may
 * ask there. The page can't: main adds it to what the page asks, and the page never sees it.
 */
export function passFrom(socket: () => string, now: () => number) {
  let held: string | null = null;
  let asked: { page: string; at: number } | null = null;
  let isRefused = false;
  let asking: Promise<void> | null = null;

  /** Asks for a pass. A failure leaves the page to ask for a code. */
  const ask = (page: string) => {
    asked = { page, at: now() };
    isRefused = false;
    asking ??= given(socket())
      .then((pass) => {
        held = pass;
      })
      .catch((error: unknown) => {
        held = null;
        console.error(`bazhen: the window got no pass: ${String(error)}`);
      })
      .finally(() => {
        asking = null;
      });
    return asking;
  };
  return {
    /** The pass to add to a request; null where the daemon gave none. */
    held: () => held,
    /** Sees to a pass for the page at `page`, before it is opened and now and then after. */
    async check(page: string): Promise<void> {
      const age = asked?.page === page ? now() - asked.at : Infinity;
      if (age >= RENEW_AFTER_MS || (isRefused && age >= PAUSE_MS)) await ask(page);
    },
    /** The page was refused: the daemon may have started again, and takes no pass from before. */
    async refused(page: string): Promise<void> {
      isRefused = true;
      await this.check(page);
    },
  };
}

/** A pass of the daemon on `socket`; null from an older Bazhen, which has no such route. */
const given = (socket: string) =>
  new Promise<string | null>((resolve, reject) => {
    const asked = request({
      socketPath: socket,
      method: "POST",
      path: "/v1/pass/desktop",
      headers: { host: "localhost" },
      agent: false,
      signal: AbortSignal.timeout(PATIENCE_MS),
    });
    asked.on("error", reject);
    asked.on("response", (answer) => {
      text(answer)
        .then((said) => (answer.statusCode === 200 ? passIn(JSON.parse(said)) : null))
        .then(resolve, reject);
    });
    asked.end();
  });

function passIn(said: unknown): string {
  if (typeof said === "object" && said !== null && "pass" in said && typeof said.pass === "string")
    return said.pass;
  throw new Error("Bazhen's answer holds no pass");
}

/** Whether `url`, of a request or a socket, is in the API of the page at `origin`. */
export function isApi(url: string, origin: string): boolean {
  const { origin: at, pathname } = new URL(url.replace(/^ws/, "http"));
  return at === origin && pathname.startsWith("/v1/");
}

/** `headers` with `pass` added, or as they are where the page shows one of its own. */
export function withPass(
  headers: Record<string, string>,
  pass: string | null,
): Record<string, string> {
  const showsItsOwn = Object.entries(headers).some(
    ([name, value]) =>
      /^authorization$/i.test(name) ||
      (/^sec-websocket-protocol$/i.test(name) && value.includes("bazhen.pass.")),
  );
  return pass === null || showsItsOwn ? headers : { ...headers, Authorization: `Bearer ${pass}` };
}
