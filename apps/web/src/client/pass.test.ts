import { describe, expect, it } from "vitest";
import type { SocketEvents } from "./client.ts";
import { ProblemError } from "./http.ts";
import type { Key, Keys } from "./key.ts";
import {
  APP_RENEWS_MS,
  type Bare,
  READ_AGAIN_MS,
  RENEW_AFTER_MS,
  STORAGE_MS,
  showingPass,
} from "./pass.ts";

const ORIGIN = "http://127.0.0.1:7900";
const DAEMON = "host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const LIFE_MS = 10 * 60 * 1000;
const refuse = (error: string, status = 401) => Response.json({ error, message: "no" }, { status });

/** Lets what waits on answers already given run. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/** A key that signs a proof by saying who it is, for what, and with which nonce. */
const keyOf = (name: string): Key => ({
  name,
  proof: (url, nonce) => Promise.resolve([name, url, nonce].join(" ")),
});

/** What a page hears a socket by, with the codes it was closed with. */
const eventsOf = (): SocketEvents & { closes: number[] } => {
  const closes: number[] = [];
  return {
    closes,
    open: () => undefined,
    message: () => undefined,
    close: (code) => closes.push(code),
  };
};

/** A daemon and a browser that knows it, with the `keys` it keeps, by the daemon's id. */
function world(kept: string[] = ["one"]) {
  let clock = 0;
  let passes = 0;
  let made = 0;
  const good = new Set<string>();
  const known = new Set(kept);
  const names = new Map<string, string>(kept.map((name) => [DAEMON, name]));
  const asked: { path: string; pass: string | null; body: unknown }[] = [];
  const sockets: { protocols: string[]; events: SocketEvents }[] = [];
  const shows: (() => void)[] = [];
  const timers: { run: () => void; ms: number }[] = [];
  /** The ends of the time the browser's storage has. */
  const storage: typeof timers = [];
  /** What the daemon answers with for a while, by the path. */
  const instead = new Map<string, () => Response | Promise<Response>>();
  /** Whether it lets in a request that shows no pass. */
  const open = { toAll: false };
  const keys: Keys = {
    any: () => Promise.resolve(names.size > 0),
    of: (id) => {
      const name = names.get(id);
      return Promise.resolve(name === undefined ? null : keyOf(name));
    },
    create: () => {
      const name = `made-${++made}`;
      const keep = (id: string) => Promise.resolve(void names.set(id, name));
      return Promise.resolve({ key: keyOf(name), keep });
    },
    forget: (id, key) => {
      if (names.get(id) === key.name) names.delete(id);
      return Promise.resolve();
    },
  };
  const answer = (path: string, headers: Headers) => {
    const [name, url, nonce] = (headers.get("dpop") ?? "").split(" ");
    if (path === "/v1/pass/challenge") {
      return Response.json({ daemonId: DAEMON }, { headers: { "dpop-nonce": `n${asked.length}` } });
    }
    if (path === "/v1/pass" || path === "/v1/pairing") {
      if (url !== `${ORIGIN}${path}` || !nonce?.startsWith("n")) return refuse("invalid", 400);
      if (path === "/v1/pairing") {
        known.add(name ?? "");
        return Response.json({ deviceId: "dev_1", name: "Phone" });
      }
      if (!known.has(name ?? "")) return refuse("unpaired");
      const pass = `p${++passes}`;
      good.add(pass);
      return Response.json({ pass, expiresInMs: LIFE_MS });
    }
    const pass = headers.get("authorization")?.replace("Bearer ", "");
    if (pass === undefined) return open.toAll ? new Response("in") : refuse("unpaired");
    return good.has(pass) ? new Response("in") : refuse("pass_expired");
  };
  const bare: Bare = {
    origin: ORIGIN,
    fetch: async (path, init) => {
      const headers = new Headers(init?.headers);
      asked.push({ path, pass: headers.get("authorization"), body: init?.body ?? null });
      await Promise.resolve();
      return instead.get(path)?.() ?? answer(path, headers);
    },
    socket: (_path, events, protocols) => {
      sockets.push({ protocols, events });
      return { send: () => undefined, close: () => undefined };
    },
    now: () => clock,
    setTimeout: (run, ms) => {
      const all = ms === STORAGE_MS ? storage : timers;
      return all.push({ run, ms });
    },
    visible: () => true,
    onVisibility: (listener) => {
      shows.push(listener);
      return () => undefined;
    },
  };
  const shown = showingPass(bare, keys);
  return {
    shown,
    asked,
    paths: () => asked.map(({ path }) => path),
    sockets,
    instead,
    open,
    known,
    names,
    timers,
    storage,
    keys,
    restart: () => good.clear(),
    wait: (ms: number) => {
      clock += ms;
    },
    show: () => shows.forEach((show) => show()),
    read: async (path = "/v1/a", init?: RequestInit) => {
      const res = await shown.fetch(path, init);
      return [res.status, await res.text()] as const;
    },
  };
}

const IN = [200, "in"] as const;
const TO_GET_ONE = ["/v1/pass/challenge", "/v1/pass"];

describe("a page of a paired browser", () => {
  it("gets one pass before its first requests and shows it on each", async () => {
    const page = world();
    expect(await Promise.all([page.read("/v1/a"), page.read("/v1/b")])).toEqual([IN, IN]);
    expect(page.paths()).toEqual([...TO_GET_ONE, "/v1/a", "/v1/b"]);
    expect(page.asked.map(({ pass }) => pass)).toEqual([null, null, "Bearer p1", "Bearer p1"]);
    expect(page.shown.showsPass()).toBe(true);
  });

  it("asks for the next beside its first use after eight minutes, and waits for it after ten", async () => {
    const page = world();
    await page.read();
    page.wait(RENEW_AFTER_MS - 1);
    await page.read();
    expect(page.paths()).toHaveLength(4);
    page.wait(1);
    await page.read();
    await settle();
    expect(page.asked.filter(({ path }) => path === "/v1/a").at(-1)?.pass).toBe("Bearer p1");
    await page.read();
    expect(page.asked.at(-1)?.pass).toBe("Bearer p2");
    page.wait(LIFE_MS);
    await page.read();
    expect(page.asked.at(-1)?.pass).toBe("Bearer p3");
  });

  it("asks for the next as it comes back into sight", async () => {
    const page = world();
    await page.read();
    page.wait(LIFE_MS);
    page.show();
    await settle();
    expect(page.paths()).toEqual([...TO_GET_ONE, "/v1/a", ...TO_GET_ONE]);
  });

  it("repeats what a daemon that started again refused, a POST too, once and with one new pass", async () => {
    const page = world();
    await page.read();
    page.restart();
    const post = { method: "POST", body: "{}" };
    const answers = await Promise.all([page.read("/v1/do", post), page.read("/v1/b")]);
    expect(answers).toEqual([IN, IN]);
    expect(page.paths().filter((path) => path === "/v1/pass")).toHaveLength(2);
    const posts = page.asked.filter(({ path }) => path === "/v1/do");
    expect(posts.map(({ pass, body }) => [pass, body])).toEqual([
      ["Bearer p1", "{}"],
      ["Bearer p2", "{}"],
    ]);
  });

  it("proves its key again where the daemon says the proof came too late", async () => {
    const page = world();
    let late = true;
    page.instead.set("/v1/pass", () => {
      page.instead.delete("/v1/pass");
      late = false;
      return refuse("pass_expired");
    });
    expect([await page.read(), late]).toEqual([IN, false]);
    expect(page.paths()).toEqual([...TO_GET_ONE, ...TO_GET_ONE, "/v1/a"]);
  });

  it("shows its pass on a socket by the subprotocols", async () => {
    const page = world();
    page.shown.socket("/v1/views", eventsOf());
    await settle();
    expect(page.sockets.map(({ protocols }) => protocols)).toEqual([["bazhen", "bazhen.pass.p1"]]);
  });

  it("gets another pass once a socket didn't open, as it isn't told why", async () => {
    const page = world();
    const events = eventsOf();
    page.shown.socket("/v1/views", events);
    await settle();
    page.restart();
    page.sockets[0]?.events.close(1006);
    page.shown.socket("/v1/views", eventsOf());
    await settle();
    expect(events.closes).toEqual([1006]);
    expect(page.sockets.at(-1)?.protocols.at(-1)).toBe("bazhen.pass.p2");
    // One that had opened says nothing of the pass.
    page.sockets.at(-1)?.events.open();
    page.sockets.at(-1)?.events.close(1006);
    page.shown.socket("/v1/views", eventsOf());
    await settle();
    expect(page.sockets.at(-1)?.protocols.at(-1)).toBe("bazhen.pass.p2");
  });

  it("closes a socket that no daemon answers a pass for, and opens none once it was closed", async () => {
    const page = world();
    const events = eventsOf();
    page.instead.set("/v1/pass/challenge", () => Promise.reject(new TypeError("fetch failed")));
    page.shown.socket("/v1/views", events);
    await settle();
    expect([events.closes, page.sockets]).toEqual([[1006], []]);
    page.instead.clear();
    page.shown.socket("/v1/views", eventsOf()).close();
    await settle();
    expect(page.sockets).toEqual([]);
  });
});

describe("a browser whose key the daemon refuses", () => {
  it("forgets it, asks once with no pass, and says it was removed", async () => {
    const page = world();
    await page.read();
    page.known.clear();
    page.restart();
    expect((await page.read())[0]).toBe(401);
    expect(page.asked.slice(-3).map(({ path, pass }) => [path, pass])).toEqual([
      ["/v1/pass/challenge", null],
      ["/v1/pass", null],
      ["/v1/a", null],
    ]);
    expect([page.names.size, page.shown.unpairedAs()]).toEqual([0, "removed"]);
    await page.read();
    expect(page.paths().filter((path) => path === "/v1/pass")).toHaveLength(2);
  });

  it("goes on without one on Bazhen's own computer, which needs none", async () => {
    const page = world();
    page.known.clear();
    page.open.toAll = true;
    expect(await page.read()).toEqual(IN);
  });

  it("says a key paired on Bazhen's own computer counts only there, and keeps it", async () => {
    const page = world();
    page.instead.set("/v1/a", () => refuse("unpaired"));
    expect((await page.read())[0]).toBe(401);
    expect([page.names.size, page.shown.unpairedAs()]).toEqual([1, "here"]);
  });
});

describe("a browser with no key", () => {
  it("asks for no challenge and no pass, and opens a socket as ever", async () => {
    const page = world([]);
    page.open.toAll = true;
    expect(await page.read()).toEqual(IN);
    page.shown.socket("/v1/views", eventsOf());
    await settle();
    expect(page.paths()).toEqual(["/v1/a"]);
    expect(page.sockets.map(({ protocols }) => protocols)).toEqual([[]]);
    expect(page.shown.showsPass()).toBe(false);
  });

  it("is never unpaired otherwise than as a new one", async () => {
    const page = world([]);
    expect([(await page.read())[0], page.shown.unpairedAs()]).toEqual([401, "new"]);
  });

  it("pairs with a key of its own that it keeps from the daemon's yes on", async () => {
    const page = world([]);
    page.instead.set("/v1/pairing", () => refuse("pairing_failed"));
    const pair = { method: "POST", body: "{}" };
    expect((await page.read("/v1/pairing", pair))[0]).toBe(401);
    expect(page.names.size).toBe(0);
    page.instead.clear();
    expect((await page.read("/v1/pairing", pair))[0]).toBe(200);
    expect([...page.names.values()]).toEqual(["made-2"]);
    expect(await page.read()).toEqual(IN);
  });

  it("says in plain words why it can't keep a key", async () => {
    const page = world([]);
    page.keys.create = () => Promise.reject(new Error("why"));
    const failed = await page.shown.fetch("/v1/pairing").catch((error: unknown) => error);
    expect(failed).toBeInstanceOf(ProblemError);
    expect(failed).toHaveProperty("message", "why");
  });

  it("waits a little for the desktop app to get the pass it puts on", async () => {
    const page = world([]);
    page.instead.set("/v1/a", () => refuse("pass_expired"));
    const reading = page.read();
    await settle();
    expect(page.timers.map(({ ms }) => ms)).toEqual(APP_RENEWS_MS.slice(0, 1));
    page.instead.set("/v1/a", () => new Response("in"));
    page.timers[0]?.run();
    expect(await reading).toEqual(IN);
  });
});

const badGateway = () => new Response("bad gateway", { status: 502 });
const lost = () => Promise.reject(new Error("the storage went away"));

describe("a paired browser is never taken for an unpaired one", () => {
  it.each(["/v1/pass/challenge", "/v1/pass"])(
    "where %s failed, as through a proxy while Bazhen restarts: it says so, then goes on",
    async (path) => {
      const page = world();
      page.instead.set(path, badGateway);
      const answers = await Promise.all([page.read("/v1/a"), page.read("/v1/b")]);
      page.instead.clear();
      expect(answers).toEqual([
        [502, "bad gateway"],
        [502, "bad gateway"],
      ]);
      expect(page.paths()).not.toContain("/v1/a");
      expect(await page.read()).toEqual(IN);
    },
  );

  it("where a refused pass can't be renewed at once: it says so, then goes on", async () => {
    const page = world();
    await page.read();
    page.restart();
    page.instead.set("/v1/pass/challenge", badGateway);
    expect((await page.read())[0]).toBe(502);
    page.instead.clear();
    expect(await page.read()).toEqual(IN);
  });

  it("where the renewal beside a use failed: its pass is still good", async () => {
    const page = world();
    await page.read();
    page.wait(RENEW_AFTER_MS);
    page.instead.set("/v1/pass/challenge", badGateway);
    await page.read();
    await settle();
    expect(await page.read()).toEqual(IN);
    const reads = page.asked.filter(({ path }) => path === "/v1/a");
    expect(reads.map(({ pass }) => pass)).toEqual(["Bearer p1", "Bearer p1", "Bearer p1"]);
  });

  it.each(["any", "of"] as const)(
    "where the browser's storage failed for a moment, asked by %s",
    async (name) => {
      const page = world();
      const before = page.keys[name];
      page.keys[name] = lost;
      const reading = page.read();
      await settle();
      expect(page.timers.map(({ ms }) => ms)).toEqual(READ_AGAIN_MS.slice(0, 1));
      Object.assign(page.keys, { [name]: before });
      page.timers[0]?.run();
      expect(await reading).toEqual(IN);
    },
  );

  it("where another tab paired while its old key was being refused", async () => {
    const page = world();
    await page.read();
    page.known.clear();
    page.restart();
    page.instead.set("/v1/pass", () => {
      page.instead.clear();
      page.known.add("other-tab");
      page.names.set(DAEMON, "other-tab");
      return refuse("unpaired");
    });
    expect(await page.read()).toEqual(IN);
    expect([page.names.get(DAEMON), page.shown.unpairedAs()]).toEqual(["other-tab", "new"]);
  });

  it("where another tab paired since", async () => {
    const page = world([]);
    expect((await page.read())[0]).toBe(401);
    page.known.add("other-tab");
    page.names.set(DAEMON, "other-tab");
    expect(await page.read()).toEqual(IN);
  });
});

it("asks for one challenge, not one a request, where its key is another daemon's", async () => {
  const page = world();
  page.names.clear();
  page.names.set("host_another", "one");
  page.open.toAll = true;
  await page.read();
  await page.read();
  expect(page.paths()).toEqual(["/v1/pass/challenge", "/v1/a", "/v1/a"]);
});

it("waits once, and not for ever, for a browser's storage that never answers", async () => {
  const page = world([]);
  page.open.toAll = true;
  page.keys.any = () => new Promise(() => undefined);
  const first = page.read();
  await settle();
  expect([page.paths(), page.storage.map(({ ms }) => ms)]).toEqual([[], [STORAGE_MS]]);
  page.storage[0]?.run();
  expect([await first, await page.read()]).toEqual([IN, IN]);
  expect(page.storage).toHaveLength(1);
});
