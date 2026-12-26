import { mkdtempSync, rmSync } from "node:fs";
import { type Server, createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CHECK_EVERY_MS, PAUSE_MS, cookieOf, isRefusal, pairing } from "./pairing.ts";

let dir = "";
let socket = "";
const servers: Server[] = [];
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-pairing-"));
  socket = join(dir, "bazhen.sock");
});
afterEach(() => {
  for (const server of servers.splice(0)) server.close();
  rmSync(dir, { recursive: true, force: true });
  vi.restoreAllMocks();
});

/**
 * A daemon whose page answers `page` when asked for the devices, and whose socket pairs with
 * `cookie`, or has no such route; and the window's side of it.
 */
async function beside(page: number, cookie: string | null = "bazhen_device=new") {
  const daemon = { page, asked: [] as string[], time: 0 };
  const kept: string[] = [];
  const http = createServer((asked, answer) => {
    daemon.asked.push(`${asked.method} ${asked.url} ${asked.headers.cookie}`);
    answer.writeHead(daemon.page).end();
  });
  const own = createServer((asked, answer) => {
    daemon.asked.push(`socket ${asked.method} ${asked.url}`);
    answer.writeHead(cookie === null ? 404 : 200, cookie === null ? {} : { "set-cookie": cookie });
    answer.end();
  });
  servers.push(http, own);
  await new Promise<void>((resolve) => http.listen(0, "127.0.0.1", resolve));
  await new Promise<void>((resolve) => own.listen(socket, resolve));
  const origin = `http://127.0.0.1:${Object(http.address()).port}`;
  const jar = {
    read: () => Promise.resolve("bazhen_device=old"),
    keep: (_page: string, setCookie: string) => {
      kept.push(setCookie);
      return Promise.resolve();
    },
  };
  return { daemon, kept, origin, window: pairing(socket, jar, () => daemon.time) };
}
const DEVICES = "GET /v1/devices bazhen_device=old";
const PAIR = "socket POST /v1/pairing/desktop";

describe("the window's pairing", () => {
  it.each([401, 403])("is got over the socket when the page answers %i", async (status) => {
    const { daemon, kept, origin, window } = await beside(status);
    await window.check(origin);
    expect([daemon.asked, kept]).toEqual([[DEVICES, PAIR], ["bazhen_device=new"]]);
  });

  it("is left as it is while it stands, and looked at again now and then", async () => {
    const { daemon, kept, origin, window } = await beside(200);
    await window.check(origin);
    daemon.time = CHECK_EVERY_MS - 1;
    await window.check(origin);
    daemon.time = CHECK_EVERY_MS;
    await window.check(origin);
    expect([daemon.asked, kept]).toEqual([[DEVICES, DEVICES], []]);
  });

  it("is got again when the page is refused, once for refusals that come together", async () => {
    const { daemon, origin, window } = await beside(200);
    await Promise.all([window.refused(origin), window.refused(origin)]);
    expect(daemon.asked).toEqual([PAIR]);
  });

  it("isn't got again within the pause, however often the page is refused", async () => {
    const { daemon, origin, window } = await beside(401);
    await window.check(origin);
    daemon.time = PAUSE_MS - 1;
    await window.refused(origin);
    expect(daemon.asked).toEqual([DEVICES, PAIR]);
    daemon.time = PAUSE_MS;
    await window.refused(origin);
    expect(daemon.asked).toEqual([DEVICES, PAIR, PAIR]);
  });

  it("is looked at again as the pause ends when the page was refused within it", async () => {
    const { daemon, origin, window } = await beside(200);
    await window.refused(origin);
    daemon.page = 401;
    await window.refused(origin);
    daemon.time = PAUSE_MS - 1;
    await window.check(origin);
    expect(daemon.asked).toEqual([PAIR]);
    daemon.time = PAUSE_MS;
    await window.check(origin);
    expect(daemon.asked).toEqual([PAIR, DEVICES, PAIR]);
  });

  it("is left to a code by a Bazhen that has no such route, or none on the socket", async () => {
    const said = vi.spyOn(console, "error").mockReturnValue();
    const older = await beside(401, null);
    await older.window.check(older.origin);
    servers.pop()?.close();
    older.daemon.time = PAUSE_MS;
    await older.window.refused(older.origin);
    expect([older.kept, said.mock.calls.length]).toEqual([[], 1]);
  });
});

describe("cookieOf", () => {
  const PAGE = "http://127.0.0.1:7911";
  it("reads the cookie the daemon sets, for the API alone and as long as it said", () => {
    const set = "bazhen_device=abc; Path=/v1; HttpOnly; SameSite=Strict; Max-Age=86400";
    expect(cookieOf(PAGE, set, 5_999)).toEqual({
      url: `${PAGE}/v1`,
      name: "bazhen_device",
      value: "abc",
      path: "/v1",
      httpOnly: true,
      sameSite: "strict",
      expirationDate: 86_405,
    });
  });

  it.each(["", "bazhen_device", "bazhen_device=abc; Path=/v1"])("takes no %j", (set) => {
    expect(cookieOf(PAGE, set, 0)).toBeNull();
  });
});

describe("isRefusal", () => {
  const PAGE = "http://127.0.0.1:7911";
  it.each([
    [`${PAGE}/v1/state`, 401, true],
    [`${PAGE}/v1/state`, 403, false],
    [`${PAGE}/other`, 401, false],
    ["http://127.0.0.1:7912/v1/state", 401, false],
  ])("of %s with %i is %s", (url, status, is) => {
    expect(isRefusal(url, status, PAGE)).toBe(is);
  });
});
