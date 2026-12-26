import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { type Server, createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { findPage } from "./find.ts";

const UID = process.getuid?.() ?? -1;
let dir = "";
let socket = "";
let server: Server | null = null;
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-find-"));
  socket = join(dir, "bazhen.sock");
});
afterEach(() => {
  server?.close();
  server = null;
  rmSync(dir, { recursive: true, force: true });
});

/** A daemon on the socket, that answers health with `health`. */
async function answers(health: string) {
  const daemon = createServer((asked, answer) => {
    answer.end(asked.url === "/v1/health" ? health : "");
  });
  server = daemon;
  await new Promise<void>((resolve) => daemon.listen(socket, resolve));
}
const ok = { status: "ok", protocolId: "a" };

describe("findPage", () => {
  it("gives the page the daemon on the socket names", async () => {
    await answers(JSON.stringify({ ...ok, page: "http://127.0.0.1:7911" }));
    expect(await findPage(socket, UID)).toEqual({ page: "http://127.0.0.1:7911" });
  });

  it("knows a daemon too old to name one", async () => {
    await answers(JSON.stringify(ok));
    expect(await findPage(socket, UID)).toBe("older");
  });

  it("finds nothing where there is no socket, and where nothing answers on it", async () => {
    const missing = await findPage(socket, UID);
    writeFileSync(socket, "");
    expect([missing, await findPage(socket, UID)]).toEqual(["absent", "absent"]);
  });

  it("takes no socket that is another person's", async () => {
    await answers(JSON.stringify({ ...ok, page: "http://127.0.0.1:7911" }));
    expect(await findPage(socket, UID + 1)).toBe("absent");
  });

  it.each([
    `"http://192.168.1.4:7900"`,
    `"http://example.com"`,
    `"https://127.0.0.1:7900"`,
    `"file:///etc/passwd"`,
    `7900`,
    `null`,
  ])("takes no page at %s", async (page) => {
    await answers(`{"status":"ok","protocolId":"a","page":${page}}`);
    expect(await findPage(socket, UID)).toBe("absent");
  });
});
