import { mkdtempSync, rmSync } from "node:fs";
import { type Server, createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PAUSE_MS, RENEW_AFTER_MS, isApi, passFrom, withPass } from "./pass.ts";

let dir = "";
let socket = "";
const servers: Server[] = [];
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-pass-"));
  socket = join(dir, "bazhen.sock");
});
afterEach(() => {
  for (const server of servers.splice(0)) server.close();
  rmSync(dir, { recursive: true, force: true });
  vi.restoreAllMocks();
});

const PAGE = "http://127.0.0.1:7911";

/** A daemon whose socket gives passes p1, p2 and on, or answers `instead`; and the window's side of it. */
async function beside(instead?: { status: number; body: string }) {
  const daemon = { asked: [] as string[], time: 0 };
  const own = createServer((asked, answer) => {
    daemon.asked.push(`${asked.method} ${asked.url}`);
    answer.writeHead(instead?.status ?? 200);
    answer.end(
      instead?.body ?? JSON.stringify({ pass: `p${daemon.asked.length}`, expiresInMs: 600_000 }),
    );
  });
  servers.push(own);
  await new Promise<void>((resolve) => own.listen(socket, resolve));
  return {
    daemon,
    pass: passFrom(
      () => socket,
      () => daemon.time,
    ),
  };
}
const ASK = "POST /v1/pass/desktop";

describe("the window's pass", () => {
  it("is got over the socket before the page opens, and again after eight minutes", async () => {
    const { daemon, pass } = await beside();
    const before = pass.held();
    await pass.check(PAGE);
    daemon.time = RENEW_AFTER_MS - 1;
    await pass.check(PAGE);
    expect([before, pass.held(), daemon.asked]).toEqual([null, "p1", [ASK]]);
    daemon.time = RENEW_AFTER_MS;
    await pass.check(PAGE);
    expect([pass.held(), daemon.asked]).toEqual(["p2", [ASK, ASK]]);
  });

  it("is got again once the page is refused, once for refusals that come together", async () => {
    const { daemon, pass } = await beside();
    await pass.check(PAGE);
    daemon.time = PAUSE_MS;
    await Promise.all([pass.refused(PAGE), pass.refused(PAGE)]);
    expect([pass.held(), daemon.asked]).toEqual(["p2", [ASK, ASK]]);
  });

  it("isn't got again within the pause, and is as the pause ends", async () => {
    const { daemon, pass } = await beside();
    await pass.check(PAGE);
    await pass.refused(PAGE);
    daemon.time = PAUSE_MS - 1;
    await pass.check(PAGE);
    expect(daemon.asked).toEqual([ASK]);
    daemon.time = PAUSE_MS;
    await pass.check(PAGE);
    expect(daemon.asked).toEqual([ASK, ASK]);
  });

  it("is got anew for a page at another address", async () => {
    const { daemon, pass } = await beside();
    await pass.check(PAGE);
    await pass.check("http://127.0.0.1:7912");
    expect(daemon.asked).toEqual([ASK, ASK]);
  });

  it("is none from a Bazhen that has no such route, nor from one that isn't there", async () => {
    const said = vi.spyOn(console, "error").mockReturnValue();
    const older = await beside({ status: 404, body: "" });
    await older.pass.check(PAGE);
    expect([older.pass.held(), said.mock.calls.length]).toEqual([null, 0]);
    servers.pop()?.close();
    older.daemon.time = RENEW_AFTER_MS;
    await older.pass.check(PAGE);
    expect([older.pass.held(), said.mock.calls.length]).toEqual([null, 1]);
  });
});

describe("isApi", () => {
  it.each([
    [`${PAGE}/v1/state`, true],
    ["ws://127.0.0.1:7911/v1/views", true],
    [`${PAGE}/other`, false],
    ["http://127.0.0.1:7912/v1/state", false],
    ["https://127.0.0.1:7911/v1/state", false],
    ["http://127.0.0.1.example.com:7911/v1/state", false],
  ])("of %s is %s", (url, is) => {
    expect(isApi(url, PAGE)).toBe(is);
  });
});

describe("withPass", () => {
  it("adds the pass, but not to what shows the page's own, and nothing where there is none", () => {
    const own = [
      { authorization: "Bearer a" },
      { "Sec-WebSocket-Protocol": "bazhen, bazhen.pass.a" },
    ];
    expect([withPass({ Accept: "*/*" }, "p"), withPass({}, null)]).toEqual([
      { Accept: "*/*", Authorization: "Bearer p" },
      {},
    ]);
    expect(own.map((headers) => withPass(headers, "p"))).toEqual(own);
  });
});
