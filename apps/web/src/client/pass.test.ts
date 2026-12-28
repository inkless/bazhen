import { describe, expect, it } from "vitest";
import type { SocketEvents } from "./client.ts";
import { ProblemError } from "./http.ts";
import type { Key, Keys } from "./key.ts";
import {
  APP_RENEWS_MS,
  APART_MS,
  type Bare,
  LAST_RENEWAL_MS,
  READ_AGAIN_MS,
  RENEW_AFTER_MS,
  STORAGE_MS,
  showingPass,
} from "./pass.ts";
import { ANSWER_MS, type News, company } from "./reach.ts";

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
    begin: () => undefined,
    open: () => undefined,
    message: () => undefined,
    close: (code) => closes.push(code),
  };
};

/** An answer that never comes, unless `signal` gives it up. */
const untilAborted = (signal: AbortSignal | null | undefined) =>
  new Promise<Response>((_resolve, reject) => {
    signal?.addEventListener("abort", () => reject(new DOMException("given up", "AbortError")));
  });

/** A daemon and a browser that knows it, with the `keys` it keeps, by the daemon's id. */
function world(kept: string[] = ["one"]) {
  let clock = 0;
  let passes = 0;
  let made = 0;
  const good = new Set<string>();
  const known = new Set(kept);
  const names = new Map<string, string>(kept.map((name) => [DAEMON, name]));
  const asked: {
    path: string;
    pass: string | null;
    body: unknown;
    on: string;
    cache: string | undefined;
  }[] = [];
  const sockets: { protocols: string[]; events: SocketEvents }[] = [];
  const shows: (() => void)[] = [];
  const onlines: (() => void)[] = [];
  const timers: { run: () => void; ms: number; id: number }[] = [];
  let nextTimer = 0;
  let latest = { run: () => undefined as void, ms: 0 };
  /** The ends of the time the browser's storage has. */
  const storage: typeof timers = [];
  /** When it looks whether to change its connection again. */
  const changes: typeof timers = [];
  /** What the daemon answers with for a while, by the path. */
  const instead = new Map<string, () => Response | Promise<Response>>();
  /** The paths that get no answer, as on a connection that died. */
  const silent = new Set<string>();
  /** The connections that died: a browser has one for requests with credentials, one for others. */
  const dead = new Set<string>();
  /** Which requests, by their number, get an answer all the same, as on a new connection. */
  const lives = new Set<number>();
  let given = 0;
  const others = company();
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
  const bare: Omit<Bare, "onNews"> = {
    origin: ORIGIN,
    fetch: async (path, init) => {
      const headers = new Headers(init?.headers);
      const on = init?.credentials ?? "same-origin";
      asked.push({
        path,
        pass: headers.get("authorization"),
        body: init?.body ?? null,
        on,
        cache: init?.cache,
      });
      const nth = asked.length;
      await Promise.resolve();
      if (silent.has(path) || (dead.has(on) && !lives.has(nth))) {
        return untilAborted(init?.signal).finally(() => given++);
      }
      return instead.get(path)?.() ?? answer(path, headers);
    },
    socket: (_path, events, protocols) => {
      sockets.push({ protocols, events });
      return { send: () => undefined, close: () => undefined };
    },
    now: () => clock,
    setTimeout: (run, ms) => {
      const all = { [STORAGE_MS]: storage, [APART_MS]: changes }[ms] ?? timers;
      latest = { run, ms };
      all.push({ run, ms, id: ++nextTimer });
      return nextTimer;
    },
    clearTimeout: (timer) => {
      for (const all of [timers, changes]) {
        const at = all.findIndex(({ id }) => id === timer);
        if (at >= 0) all.splice(at, 1);
      }
    },
    visible: () => true,
    onVisibility: (listener) => {
      shows.push(listener);
      return () => undefined;
    },
    onOnline: (listener) => {
      onlines.push(listener);
      return () => undefined;
    },
  };
  const shown = showingPass({ ...bare, ...others }, keys);
  return {
    shown,
    asked,
    paths: () => asked.map(({ path }) => path),
    sockets,
    instead,
    silent,
    dead,
    lives,
    /** How many requests that got no answer were given up. */
    given: () => given,
    tell: (news: News) => others.tell(news),
    open,
    known,
    names,
    timers,
    storage,
    changes,
    latest: () => latest,
    keys,
    restart: () => good.clear(),
    wait: (ms: number) => {
      clock += ms;
    },
    show: () => shows.forEach((show) => show()),
    goOnline: () => onlines.forEach((online) => online()),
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

/** A page back from an absence its pass ended in, that asks for the next and hears nothing. */
async function back() {
  const page = world();
  await page.read();
  page.wait(LIFE_MS);
  page.silent.add("/v1/pass/challenge");
  page.asked.length = 0;
  page.show();
  page.shown.socket("/v1/views", eventsOf());
  page.shown.socket("/v1/terminals/a/stream", eventsOf());
  await settle();
  return page;
}

describe("a page whose pass gets no answer, as on a connection that died while it was away", () => {
  it("asks again after a second, once for all its connections, and opens them with what it gets", async () => {
    const page = await back();
    const first = [page.paths(), page.timers.map(({ ms }) => ms), page.sockets.length];
    page.silent.clear();
    page.timers[0]?.run();
    await settle();
    expect(first).toEqual([["/v1/pass/challenge"], [ANSWER_MS], 0]);
    expect(page.paths().filter((path) => path !== "/v1/health")).toEqual([
      "/v1/pass/challenge",
      ...TO_GET_ONE,
    ]);
    expect(page.sockets.map(({ protocols }) => protocols.at(-1))).toEqual([
      "bazhen.pass.p2",
      "bazhen.pass.p2",
    ]);
    expect(page.timers).toEqual([]);
  });

  it("asks on another connection, as the browser keeps the dead one for the next request too", async () => {
    const page = await back();
    page.silent.clear();
    page.dead.add("same-origin");
    page.timers[0]?.run();
    await settle();
    const asked = page.asked.filter(({ path }) => path !== "/v1/health");
    expect([asked.map(({ on }) => on), page.sockets.length]).toEqual([
      ["same-origin", "omit", "omit"],
      2,
    ]);
    expect(await page.read()).toEqual(IN);
  });

  it("gives the next ones longer still after that, as the line may be slow", async () => {
    const page = await back();
    const limits: number[] = [];
    for (let tries = 0; tries < 7; tries++) {
      const limit = page.latest();
      limits.push(limit.ms);
      limit.run();
      await settle();
      page.shown.socket("/v1/views", eventsOf());
      await settle();
    }
    expect(limits).toEqual([1_000, 2_000, 4_000, 8_000, 8_000, 8_000, 16_000]);
  });

  it.each(["show", "goOnline"] as const)(
    "begins with a second again on %s, however long the last try had",
    async (name) => {
      const page = await back();
      for (let tries = 0; tries < 3; tries++) {
        page.latest().run();
        await settle();
      }
      page[name]();
      page.shown.socket("/v1/views", eventsOf());
      await settle();
      expect(page.latest().ms).toBe(ANSWER_MS);
    },
  );

  it("gives each try longer, then says it can't be reached", async () => {
    const page = await back();
    const failing = page.read().catch((error: unknown) => error);
    const limits: number[] = [];
    for (let tries = 0; tries < 3; tries++) {
      const limit = page.latest();
      limits.push(limit.ms);
      limit.run();
      await settle();
    }
    expect(limits).toEqual([ANSWER_MS, ANSWER_MS * 2, LAST_RENEWAL_MS]);
    expect([page.timers, await failing]).toEqual([[], expect.any(DOMException)]);
    expect([page.names.size, page.shown.unpairedAs()]).toEqual([1, "new"]);
  });

  it.each(["show", "goOnline"] as const)(
    "asks again at once on %s, as the try under way may be from before the network",
    async (name) => {
      const page = await back();
      page.timers[0]?.run();
      await settle();
      page.silent.clear();
      page[name]();
      await settle();
      expect([page.sockets.length, page.timers]).toEqual([2, []]);
    },
  );
});

describe("a page one of whose sockets was found dead", () => {
  it("asks on another connection from then on, and changes back for one that dies later", async () => {
    const page = world();
    await page.read();
    page.asked.length = 0;
    const dies = async () => {
      page.tell("dead");
      await page.read();
      return page.asked.at(-1)?.on;
    };
    const both = [await dies(), await dies()];
    page.wait(APART_MS);
    expect([both, await dies()]).toEqual([["omit", "omit"], "same-origin"]);
  });

  it("asks a read that waits there again on the other one, but never what isn't a read", async () => {
    const page = world();
    await page.read();
    page.dead.add("same-origin");
    page.asked.length = 0;
    const read = page.read("/v1/b");
    const ended: string[] = [];
    void page.read("/v1/c", { method: "POST" }).finally(() => ended.push("/v1/c"));
    await settle();
    page.tell("dead");
    expect(await read).toEqual(IN);
    await settle();
    expect(page.asked.filter(({ path }) => path === "/v1/b").map(({ on }) => on)).toEqual([
      "same-origin",
      "omit",
    ]);
    expect(page.paths().filter((path) => path === "/v1/c")).toHaveLength(1);
    expect(ended).toEqual([]);
  });

  it("gives up a read that waits there once its caller does", async () => {
    const page = world();
    await page.read();
    page.dead.add("same-origin");
    const caller = new AbortController();
    const read = page.read("/v1/b", { signal: caller.signal }).catch(() => "given up");
    await settle();
    caller.abort();
    expect(await read).toBe("given up");
  });

  it("has the browser look at the one it leaves, and at all it may have kept where it goes", async () => {
    const page = world();
    await page.read();
    page.dead.add("same-origin").add("omit");
    page.asked.length = 0;
    page.tell("dead");
    await settle();
    const sent = page.asked.map(({ path, on, cache }) => [path, on, cache].join(" "));
    const waits = page.timers.map(({ ms }) => ms);
    page.timers.slice().forEach((timer) => timer.run());
    await settle();
    expect([sent, waits, page.given()]).toEqual([
      [
        "/v1/health same-origin no-store",
        ...Array.from({ length: 6 }, () => "/v1/health omit no-store"),
      ],
      [ANSWER_MS, ANSWER_MS],
      7,
    ]);
  });

  it("gives up looking as soon as one there answers, as the rest then go to dead ones", async () => {
    const page = world();
    await page.read();
    page.dead.add("same-origin").add("omit");
    page.instead.set("/v1/health", () => new Response("well"));
    page.lives.add(4);
    page.asked.length = 0;
    page.tell("dead");
    await settle();
    expect([page.given(), page.timers.length]).toEqual([5, 1]);
  });

  it("asks its reads again as a socket opens, where they went off before the network was back", async () => {
    const page = world();
    await page.read();
    page.dead.add("same-origin").add("omit");
    const read = page.read("/v1/b");
    await settle();
    page.tell("dead");
    await settle();
    page.dead.clear();
    page.tell("opened");
    expect(await read).toEqual(IN);
  });

  it("changes again while a read waits and nothing there answers, as both may have died", async () => {
    const page = world();
    await page.read();
    page.dead.add("same-origin").add("omit");
    const read = page.read("/v1/b");
    await settle();
    page.tell("dead");
    await settle();
    page.dead.delete("same-origin");
    page.changes[0]?.run();
    await settle();
    expect(page.asked.filter(({ path }) => path === "/v1/b").map(({ on }) => on)).toEqual([
      "same-origin",
      "omit",
      "same-origin",
    ]);
    expect(await read).toEqual(IN);
  });

  it("stays where it changed to while something there answers, or no read waits", async () => {
    const page = world();
    await page.read();
    page.tell("dead");
    await page.read();
    page.silent.add("/v1/b");
    void page.read("/v1/b");
    await settle();
    page.changes[0]?.run();
    await settle();
    const slow = page.paths().filter((path) => path === "/v1/b").length;
    const idle = world();
    await idle.read();
    idle.dead.add("same-origin").add("omit");
    idle.tell("dead");
    await settle();
    idle.asked.length = 0;
    idle.changes[0]?.run();
    await settle();
    expect([slow, idle.paths()]).toEqual([1, []]);
  });

  it("leaves a read that is only slow alone as a socket opens", async () => {
    const page = world();
    await page.read();
    page.tell("dead");
    await page.read();
    page.silent.add("/v1/b");
    void page.read("/v1/b");
    await settle();
    page.tell("opened");
    await settle();
    expect(page.paths().filter((path) => path === "/v1/b")).toHaveLength(1);
  });

  it("stays on its connection while one is only quiet", async () => {
    const page = world();
    page.tell("silent");
    page.tell("opened");
    await page.read();
    expect(page.asked.at(-1)?.on).toBe("same-origin");
  });
});

describe("a pass that a socket makes doubtful", () => {
  it("is asked for once where two were refused with the old one, one after the other", async () => {
    const page = world();
    page.shown.socket("/v1/views", eventsOf());
    page.shown.socket("/v1/terminals/a/stream", eventsOf());
    await settle();
    page.restart();
    page.sockets[0]?.events.close(1006);
    page.shown.socket("/v1/views", eventsOf());
    await settle();
    page.sockets[1]?.events.close(1006);
    page.shown.socket("/v1/terminals/a/stream", eventsOf());
    await settle();
    expect(page.paths().filter((path) => path === "/v1/pass")).toHaveLength(2);
    expect(page.sockets.at(-1)?.protocols.at(-1)).toBe("bazhen.pass.p2");
  });

  it("isn't by one the page gave up itself", async () => {
    const page = world();
    const given = page.shown.socket("/v1/views", eventsOf());
    await settle();
    given.close();
    page.sockets[0]?.events.close(1006);
    page.shown.socket("/v1/views", eventsOf());
    await settle();
    expect(page.paths()).toEqual(TO_GET_ONE);
  });
});

it("says a socket begins only once it has the pass it waited for", async () => {
  const page = world();
  let begun = 0;
  page.shown.socket("/v1/views", { ...eventsOf(), begin: () => begun++ });
  const before = begun;
  await settle();
  expect([before, begun, page.sockets.length]).toEqual([0, 1, 1]);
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
