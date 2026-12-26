import { lstat } from "node:fs/promises";
import { request } from "node:http";
import { text } from "node:stream/consumers";

/** What the socket says: where Bazhen's page is, that it is too old to say, or nothing. */
export type Found = { readonly page: string } | "older" | "absent";

/** How long the daemon has to answer. */
const PATIENCE_MS = 5_000;

/** Asks the Bazhen on `socket` where its page is. No other place is ever tried. */
export async function findPage(socket: string, uid: number): Promise<Found> {
  try {
    // Without a runtime folder the socket is in /tmp, where anyone could have put one first.
    if ((await lstat(socket)).uid !== uid) return "absent";
    return pageIn(JSON.parse(await health(socket)));
  } catch {
    return "absent";
  }
}

const health = (socket: string) =>
  new Promise<string>((resolve, reject) => {
    const asked = request({
      socketPath: socket,
      path: "/v1/health",
      headers: { host: "localhost" },
      agent: false,
      signal: AbortSignal.timeout(PATIENCE_MS),
    });
    asked.on("error", reject);
    asked.on("response", (answer) => {
      text(answer).then(resolve, reject);
    });
    asked.end();
  });

/** The page a health answer names: http on 127.0.0.1 alone, so never another computer's. */
function pageIn(said: unknown): Found {
  if (typeof said !== "object" || said === null || !("protocolId" in said)) return "absent";
  if (!("page" in said)) return "older";
  const page = typeof said.page === "string" ? URL.parse(said.page) : null;
  const here = page?.protocol === "http:" && page.hostname === "127.0.0.1";
  return here ? { page: page.origin } : "absent";
}
