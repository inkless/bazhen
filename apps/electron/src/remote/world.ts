import { mkdtempSync, rmSync } from "node:fs";
import { request } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { World } from "./line.ts";
import { call } from "./ssh.ts";

/** How long an answer may take before there is none. */
const PATIENCE_MS = 5_000;

/** Whether anything answers by the socket at `path`: ssh takes a connection also where it leads nowhere. */
export const answers = (path: string): Promise<boolean> =>
  new Promise((resolve) => {
    const asked = request({
      socketPath: path,
      path: "/v1/health",
      headers: { host: "localhost" },
      agent: false,
      signal: AbortSignal.timeout(PATIENCE_MS),
    });
    asked.on("error", () => resolve(false));
    asked.on("response", (answer) => {
      // What it says is of no use, and one that breaks off has answered all the same.
      answer.on("error", () => undefined).resume();
      resolve(true);
    });
    asked.end();
  });

/** The world as it is, its sockets in a folder only this person may enter, until `close`. */
export function openWorld(runtimeDir: string | undefined): World & { readonly close: () => void } {
  const folder = mkdtempSync(join(runtimeDir ?? tmpdir(), "bazhen-app-"));
  let made = 0;
  return {
    call,
    socket() {
      made += 1;
      return join(folder, String(made));
    },
    answers,
    after(ms, run) {
      const timer = setTimeout(run, ms);
      return () => clearTimeout(timer);
    },
    now: () => performance.now(),
    close() {
      try {
        rmSync(folder, { recursive: true, force: true });
      } catch (error) {
        // An ssh may be making its socket in it at this moment. The folder then stays, with a socket at
        // most: the system clears the place it is in, and the app is to end all the same.
        console.error(`bazhen: the folder of its sockets stays: ${String(error)}`);
      }
    },
  };
}
