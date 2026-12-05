import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { connect, createServer, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, describe, expect, it, vi } from "vitest";
import { main, readArrived, readRun, type Viewing, watch } from "./soak.ts";

const root = mkdtempSync(join(tmpdir(), "bz-soak-run-"));
afterAll(() => rmSync(root, { recursive: true, force: true }));

/** A run's directory holding `files`, each a list of lines. */
function runDir(name: string, files: Record<string, readonly string[]>): string {
  const dir = join(root, name);
  mkdirSync(join(dir, "workers"), { recursive: true });
  for (const [file, lines] of Object.entries(files)) {
    writeFileSync(join(dir, file), lines.join("\n"));
  }
  return dir;
}

describe("readRun", () => {
  it("reads the driver's, echo timer's and workers' records, and stops at an attach not in runs", async () => {
    const attach = {
      kind: "attach",
      t: 3,
      until: 6,
      name: "f1",
      snapshot: [[1, 900_000]],
      stream: [],
    };
    const dir = runDir("whole", {
      "events.jsonl": [
        JSON.stringify({ kind: "open", t: 1, name: "f1", load: "flood" }),
        JSON.stringify(attach),
      ],
      "echo.jsonl": [JSON.stringify({ kind: "echo", t: 2, ms: 4, flooding: true })],
      "workers/f1.jsonl": [
        JSON.stringify({ kind: "marker", t: 4, name: "f1", n: 9 }),
        '{"kind":"probe","t":5,',
      ],
    });
    expect((await readRun(dir)).map((e) => [e.kind, e.t])).toEqual([
      ["open", 1],
      ["attach", 3],
      ["echo", 2],
      ["marker", 4],
    ]);

    const old = runDir("numbers", {
      "events.jsonl": [
        JSON.stringify({ kind: "open", t: 1, name: "f1", load: "flood" }),
        JSON.stringify({ ...attach, snapshot: [1, 2, 3], stream: [4] }),
      ],
    });
    await expect(readRun(old)).rejects.toThrow(
      `${join(old, "events.jsonl")}:2 is an attach whose markers aren't runs`,
    );
  });

  it("refuses an attach whose runs aren't whole marker numbers", async () => {
    const dir = runDir("fractions", {
      "events.jsonl": [
        JSON.stringify({
          kind: "attach",
          t: 3,
          until: 6,
          name: "f1",
          snapshot: [[1.5, 3]],
          stream: [],
        }),
      ],
    });
    await expect(readRun(dir)).rejects.toThrow(
      `${join(dir, "events.jsonl")}:1 is an attach whose markers aren't runs`,
    );
  });

  it("refuses an attach that doesn't say when it was last read, as runs before that recorded", async () => {
    const dir = runDir("no-until", {
      "events.jsonl": [
        JSON.stringify({ kind: "attach", t: 3, name: "f1", snapshot: [[1, 3]], stream: [] }),
      ],
    });
    await expect(readRun(dir)).rejects.toThrow(
      `${join(dir, "events.jsonl")}:1 is an attach that doesn't say when it was last read`,
    );
  });

  it("refuses a sample that doesn't say when it was listed, as runs before that recorded", async () => {
    const sample = {
      kind: "sample",
      t: 3,
      settled: false,
      daemon: null,
      holders: [],
      terminals: [],
      ptys: 0,
    };
    const dir = runDir("no-listed", {
      "events.jsonl": [JSON.stringify({ ...sample, listed: 1 }), JSON.stringify(sample)],
    });
    await expect(readRun(dir)).rejects.toThrow(
      `${join(dir, "events.jsonl")}:2 is a sample that doesn't say when it was listed`,
    );
  });
});

/** What judging `dir` again prints for daemon-memory, its profile.json naming `name`. */
async function daemonMemory(name: string): Promise<string | undefined> {
  const dir = runDir(`judged-${name}`, {
    "profile.json": [JSON.stringify({ name, hours: 24, faults: [] })],
    "events.jsonl": [
      JSON.stringify({ kind: "daemon", t: 0, up: false, why: "it was killed by SIGKILL" }),
    ],
  });
  const printed: string[] = [];
  const log = vi.spyOn(console, "log").mockImplementation((line: string) => printed.push(line));
  try {
    expect(await main(["--judge", dir])).toBe(1);
  } finally {
    log.mockRestore();
  }
  return printed
    .join("\n")
    .split("\n")
    .find((line) => line.includes("daemon-memory"));
}

describe("main --judge", () => {
  it("judges a long-life run's one daemon, which died, by the profile its directory names", async () => {
    expect(await daemonMemory("long-life")).toMatch(
      /^FAIL +daemon-memory +the daemon went down at 1970-01-01T00:00:00.000Z: it was killed by SIGKILL$/,
    );
    expect(await daemonMemory("gate")).toMatch(/^UNMEASURED +daemon-memory /);
  });
});

/** A connected pair of loopback sockets: the end the test writes, and the one a view reads. */
async function socketPair(): Promise<{ writer: Socket; reader: Socket; close: () => void }> {
  const server = createServer();
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const accepted = new Promise<Socket>((done) => server.once("connection", done));
  const address = server.address();
  if (address === null || typeof address === "string") throw new Error("no TCP address");
  const reader = connect(address.port, "127.0.0.1");
  await new Promise((done) => reader.once("connect", done));
  const writer = await accepted;
  return {
    writer,
    reader,
    close: () => {
      writer.destroy();
      reader.destroy();
      server.close();
    },
  };
}

/**
 * A view reading `reader`, whose snapshot is there at the first look. That look also arms a timer
 * due as a `holdMs` hold ends, and run before it: it writes `late` on `writer`, so the bytes reach
 * the view's socket, then keeps the thread busy past the hold, before any socket is read.
 */
function busyAsTheHoldEnds(reader: Socket, writer: Socket, holdMs: number): Viewing {
  const got: Buffer[] = [];
  reader.on("data", (chunk: Buffer) => got.push(chunk));
  let armed = false;
  return {
    hasSnapshot: () => {
      if (!armed) {
        armed = true;
        setTimeout(() => {
          writer.write("late");
          const busy = Date.now() + 50;
          while (Date.now() < busy);
        }, holdMs);
      }
      return true;
    },
    snapshot: () => Buffer.alloc(0),
    received: () => Buffer.concat(got),
  };
}

describe("watch", () => {
  it("reads what reached the view's socket while the soak was busy, before its end", async () => {
    const { writer, reader, close } = await socketPair();
    try {
      const watched = await watch(busyAsTheHoldEnds(reader, writer, 20), 20);
      expect(watched.stream.toString()).toBe("late");
    } finally {
      close();
    }
  });
});

describe("readArrived", () => {
  it("reads what reached a socket when awaited from code an I/O callback ran", async () => {
    const view = await socketPair();
    const trigger = await socketPair();
    const got: Buffer[] = [];
    view.reader.on("data", (chunk: Buffer) => got.push(chunk));
    try {
      // Run from the trigger's data callback, as an attach's end can be: bytes reach the view's
      // socket after the loop last looked, and the soak then waits for them to be read.
      const read = new Promise<string>((done) => {
        trigger.reader.once("data", () => {
          view.writer.write("late");
          const busy = Date.now() + 50;
          while (Date.now() < busy);
          void readArrived().then(() => done(Buffer.concat(got).toString()));
        });
      });
      trigger.writer.write("go");
      expect(await read).toBe("late");
    } finally {
      view.close();
      trigger.close();
    }
  });
});
