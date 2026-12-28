import { mkdtempSync, rmSync } from "node:fs";
import { type Server, type Socket, connect, createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { text } from "node:stream/consumers";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { type Door, openDoor } from "./door.ts";

let dir = "";
const ends: (() => void)[] = [];
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-door-"));
});
afterEach(() => {
  for (const end of ends.splice(0)) end();
  rmSync(dir, { recursive: true, force: true });
});

const opened = async (kept: number | null): Promise<Door> => {
  const door = await openDoor(kept);
  ends.push(door.close);
  return door;
};

/** What listens at `at` and answers each who comes with `name` and what they said. */
async function listens(at: string | number, name: string) {
  const came: Socket[] = [];
  const server: Server = createServer({ allowHalfOpen: true }, (socket) => {
    came.push(socket);
    socket.on("error", () => undefined);
    socket.on("data", (said: Buffer) => socket.write(`${name} heard ${said.toString()}`));
    socket.on("end", () => socket.end());
  });
  ends.push(() => {
    server.close();
    for (const socket of came) socket.destroy();
  });
  await new Promise<void>((resolve) => {
    if (typeof at === "string") server.listen(at, resolve);
    else server.listen(at, "127.0.0.1", resolve);
  });
  return came;
}

/** Someone who comes to `port`, and what they are told until they are let go. */
function comes(port: number) {
  const socket = connect(port, "127.0.0.1");
  ends.push(() => socket.destroy());
  // One that is turned away may be so by a reset.
  socket.on("error", () => undefined);
  return {
    socket,
    says: (said: string) => socket.write(said),
    told: () => new Promise<string>((resolve) => socket.once("data", (at) => resolve(String(at)))),
    gone: new Promise<void>((resolve) => socket.once("close", () => resolve())),
  };
}

describe("the door to another computer", () => {
  it("leads to the socket it was given, both ways, and to its end", async () => {
    await listens(join(dir, "1"), "one");
    const door = await opened(null);
    door.leadTo(join(dir, "1"));
    const socket = connect(door.port, "127.0.0.1");
    socket.end("hello");
    expect(await text(socket)).toBe("one heard hello");
    expect([door.isHeld(), door.port >= 20_000, door.port < 32_000]).toEqual([true, true, true]);
  });

  it("turns away whoever comes while it leads nowhere, or where nothing listens", async () => {
    const door = await opened(null);
    await comes(door.port).gone;
    door.leadTo(join(dir, "none"));
    await comes(door.port).gone;
    expect(door.isHeld()).toBe(true);
  });

  it("lets go of those who came by the socket before, and leads the next to the new one", async () => {
    await listens(join(dir, "1"), "one");
    await listens(join(dir, "2"), "two");
    const door = await opened(null);
    door.leadTo(join(dir, "1"));
    const early = comes(door.port);
    early.says("hello");
    expect(await early.told()).toBe("one heard hello");
    door.leadTo(join(dir, "2"));
    await early.gone;
    const late = comes(door.port);
    late.says("hello");
    expect(await late.told()).toBe("two heard hello");
  });

  it("is where it was last, or elsewhere once another program has that port", async () => {
    const first = await opened(null);
    const { port } = first;
    first.close();
    const again = await opened(port);
    expect([again.port, first.isHeld()]).toEqual([port, false]);
    again.close();
    const came = await listens(port, "another program");
    await listens(join(dir, "1"), "one");
    const moved = await opened(port);
    moved.leadTo(join(dir, "1"));
    const visitor = comes(moved.port);
    visitor.says("hello");
    expect(await visitor.told()).toBe("one heard hello");
    expect([moved.port === port, came]).toEqual([false, []]);
  });
});
