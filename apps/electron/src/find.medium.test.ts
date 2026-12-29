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
const HERE = { page: "http://127.0.0.1:7911" };

describe("findPage", () => {
  it("gives the page the daemon on the socket names", async () => {
    await answers(JSON.stringify({ ...ok, page: "http://127.0.0.1:7911" }));
    expect(await findPage(socket, UID)).toEqual({ page: "http://127.0.0.1:7911" });
  });

  it("knows a daemon too old to name one", async () => {
    await answers(JSON.stringify(ok));
    expect(await findPage(socket, UID)).toBe("older");
  });

  it("opens one a version apart, and says which is older of two further apart", async () => {
    const found = [];
    for (const v of [3, 4, 5, 6, 7]) {
      await answers(JSON.stringify({ ...ok, v, ...HERE }));
      found.push(await findPage(socket, UID, 5));
      server?.close();
    }
    expect(found).toEqual(["older", HERE, HERE, HERE, "newer"]);
  });

  it("takes one that says no version for the first, whatever the app's own", async () => {
    await answers(JSON.stringify({ ...ok, ...HERE }));
    const found = [];
    for (const own of [1, 2, 3]) found.push(await findPage(socket, UID, own));
    expect(found).toEqual([HERE, HERE, "older"]);
  });

  it("knows one too new, though it names its page in another way", async () => {
    await answers(JSON.stringify({ ...ok, v: 3 }));
    expect(await findPage(socket, UID, 1)).toBe("newer");
  });

  it.each([`0`, `-1`, `1.5`, `"1"`, `null`])("takes no version %s", async (v) => {
    await answers(`{"status":"ok","protocolId":"a","v":${v},"page":"${HERE.page}"}`);
    expect(await findPage(socket, UID)).toBe("absent");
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
