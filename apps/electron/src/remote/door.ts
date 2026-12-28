import { randomInt } from "node:crypto";
import { type Socket, connect, createServer } from "node:net";

/** The ports a door is opened at: below those a system gives out by itself, on Linux and a Mac. */
const FIRST = 20_000;
const LAST = 32_000;
/** How many ports are tried before a door is given up. */
const TRIES = 20;

/** Where the page of another computer is opened here: a port of this computer's own `127.0.0.1`. */
export interface Door {
  readonly port: number;
  /** Whether this app holds the port, so that what is sent there comes to nobody else. */
  isHeld(): boolean;
  /**
   * Leads to the socket at `path` from now on, or nowhere with null: then whoever comes is turned
   * away at once. Those who came through before go, as what they led to is no more.
   */
  readonly leadTo: (path: string | null) => void;
  readonly close: () => void;
}

/** Opens a door at `kept`, the port it had last, or at another where a program has taken that one. */
export async function openDoor(kept: number | null): Promise<Door> {
  let port = kept ?? randomInt(FIRST, LAST);
  for (let tried = 1; ; tried += 1) {
    try {
      return await doorAt(port);
    } catch (error) {
      if (tried === TRIES) throw error;
      port = randomInt(FIRST, LAST);
    }
  }
}

async function doorAt(port: number): Promise<Door> {
  let path: string | null = null;
  const inside = new Set<Socket>();

  const server = createServer({ allowHalfOpen: true }, (comes) => {
    if (path === null) {
      comes.on("error", () => comes.destroy());
      comes.destroy();
      return;
    }
    const leads = connect({ path, allowHalfOpen: true });
    for (const [one, other] of [
      [comes, leads],
      [leads, comes],
    ] as const) {
      inside.add(one);
      // Each goes as the other does; that it broke, the page sees for itself.
      one.on("error", () => one.destroy());
      one.on("close", () => {
        inside.delete(one);
        other.destroy();
      });
      one.pipe(other);
    }
  });
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", () => {
      server.off("error", reject);
      resolve();
    });
  });
  // One that can't be taken in, as with too many files open, is only that one's end.
  server.on("error", (error) => {
    console.error(`bazhen: a connection to another computer failed: ${String(error)}`);
  });

  const clear = () => {
    for (const socket of inside) socket.destroy();
  };
  return {
    port,
    isHeld: () => server.listening,
    leadTo(next) {
      if (next === path) return;
      path = next;
      clear();
    },
    close() {
      path = null;
      server.close();
      clear();
    },
  };
}
