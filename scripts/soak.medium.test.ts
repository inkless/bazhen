import { connect, createServer, type Socket } from "node:net";
import { describe, expect, it } from "vitest";
import { readArrived, type Viewing, watch } from "./soak.ts";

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
