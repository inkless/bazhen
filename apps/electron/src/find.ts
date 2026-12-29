import { lstat } from "node:fs/promises";
import { request } from "node:http";
import { text } from "node:stream/consumers";
import { UNSAID, VERSION, isVersion, spoken } from "./version.ts";

/** What the socket says: where Bazhen's page is, that it is too old or too new for this app, or nothing. */
export type Found = Home | "older" | "newer" | "absent";

/** This computer's Bazhen. */
export interface Home {
  readonly page: string;
  /** Which it is; an older one doesn't say. */
  readonly daemonId?: string | undefined;
  /** What the person calls this computer, where they said. */
  readonly name?: string | undefined;
}

/** How long the daemon has to answer. */
const PATIENCE_MS = 5_000;

/** Asks the Bazhen on `socket` where its page is, as an app of version `own`. No other place is ever tried. */
export async function findPage(socket: string, uid: number, own = VERSION): Promise<Found> {
  try {
    // Without a runtime folder the socket is in /tmp, where anyone could have put one first.
    if ((await lstat(socket)).uid !== uid) return "absent";
    return pageIn(JSON.parse(await health(socket)), own);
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
function pageIn(said: unknown, own: number): Found {
  if (typeof said !== "object" || said === null || !("protocolId" in said)) return "absent";
  const v = "v" in said ? said.v : UNSAID;
  if (!isVersion(v)) return "absent";
  const speaks = spoken(own, v);
  // First, as one too new may name its page in another way.
  if (typeof speaks === "string") return speaks === "app" ? "newer" : "older";
  if (!("page" in said)) return "older";
  const page = typeof said.page === "string" ? URL.parse(said.page) : null;
  const here = page?.protocol === "http:" && page.hostname === "127.0.0.1";
  if (!here) return "absent";
  const textAt = (key: "daemonId" | "computerName") => {
    const value: unknown = Reflect.get(said, key);
    return typeof value === "string" ? value : undefined;
  };
  return { page: page.origin, daemonId: textAt("daemonId"), name: textAt("computerName") };
}
