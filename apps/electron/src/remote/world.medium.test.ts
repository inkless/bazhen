import { chmodSync, existsSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createServer as createSocketServer } from "node:net";
import { dirname, join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { openWorld } from "./world.ts";

const ends: (() => void)[] = [];
afterEach(() => {
  for (const end of ends.splice(0)) end();
});

describe("the world a line is in", () => {
  it("has a new socket's path for each call, in a folder of the person's own that goes with it", () => {
    const world = openWorld(undefined);
    ends.push(world.close);
    const [one, two] = [world.socket(), world.socket()];
    const folder = dirname(one);
    expect([one === two, dirname(two) === folder]).toEqual([false, true]);
    expect(statSync(folder).mode & 0o777).toBe(0o700);
    // The longest a Mac takes for a socket is 103.
    expect(one.length).toBeLessThan(90);
    world.close();
    expect(existsSync(folder)).toBe(false);
  });

  it("closes though its folder can't be taken away", () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    ends.push(() => error.mockRestore());
    const world = openWorld(undefined);
    const folder = dirname(world.socket());
    writeFileSync(join(folder, "1"), "");
    chmodSync(folder, 0o500);
    ends.push(() => {
      chmodSync(folder, 0o700);
      rmSync(folder, { recursive: true });
    });
    world.close();
    expect([existsSync(folder), error.mock.calls.length]).toEqual([true, 1]);
  });

  it("knows whether anything answers by a socket", async () => {
    const world = openWorld(undefined);
    ends.push(world.close);
    const [answering, silent, nothing] = [world.socket(), world.socket(), world.socket()];
    const server = createServer((_asked, answer) => answer.writeHead(401).end());
    const closing = createSocketServer((socket) => socket.destroy());
    ends.push(() => server.close());
    ends.push(() => closing.close());
    await new Promise<void>((resolve) => server.listen(answering, resolve));
    await new Promise<void>((resolve) => closing.listen(silent, resolve));
    const answers = await Promise.all([answering, silent, nothing].map(world.answers));
    expect(answers).toEqual([true, false, false]);
  });

  it("stops a wait that is called off", async () => {
    const world = openWorld(undefined);
    ends.push(world.close);
    const ran: string[] = [];
    world.after(5, () => ran.push("called off"))();
    await new Promise<void>((resolve) => world.after(20, resolve));
    expect(ran).toEqual([]);
  });
});
