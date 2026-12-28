import { HealthStatus, VISIBILITY_HEARTBEAT_MS } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import {
  CHECK_MS,
  FIRST_RETRY_MS,
  POLICY_CLOSE,
  STEADY_MS,
  type ViewFrame,
  createClient,
} from "./client.ts";
import { type FileContent, ProblemError, UNREACHABLE } from "./http.ts";
import { BUILD, PAGE, fakePage, healthOf } from "./page.fixture.ts";
import { ANSWER_MS, SLEPT_MS } from "./reach.ts";
import { LAST_RETRY_MS, OFTEN_MS, SEEN_FOR_MS, SEEN_MS } from "./retry.ts";

const PING = { type: "ping" };
const isPing = (frame: unknown) => JSON.stringify(frame) === JSON.stringify(PING);

/** The codes a socket closes with: the daemon going away, and a connection that failed. */
const AWAY = 1001;
const FAILED = 1006;

function unpaired(): Response {
  return Response.json({ error: "unpaired", message: "pair this browser" }, { status: 401 });
}

/** What the daemon says when it couldn't tell who asks. */
const UNSURE = "Bazhen couldn't tell whether you or one of your agents is asking";

const tooLate = () =>
  Response.json(
    { error: "unavailable", message: UNSURE },
    { status: 503, headers: { "retry-after": "1" } },
  );

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/** The problem a request rejected with. */
async function problemOf(promise: Promise<unknown>) {
  try {
    await promise;
    return null;
  } catch (err) {
    return err instanceof ProblemError ? err.problem : err;
  }
}

/** Gives each of `answers` in turn. */
const inTurn = (answers: (Response | Promise<Response>)[]) => async () => {
  const answer = answers.shift();
  if (answer === undefined) throw new Error("no answer");
  return answer;
};

/** Moves `fake`'s clock on by `ms`, letting what each timer asks be answered before the next. */
async function pass(fake: ReturnType<typeof fakePage>, ms: number) {
  await settle();
  for (let passed = 0; passed < ms; passed += 250) {
    fake.advance(250);
    await settle();
  }
}

/** A client whose `/v1/a` answers each of `answers` in turn, the last one ever after, and when it was asked. */
function reader(...answers: ((fake: ReturnType<typeof fakePage>) => Response)[]) {
  const fake = fakePage();
  const start = fake.env.now();
  const askedAt: number[] = [];
  fake.page.routes.set("/v1/a", () => {
    askedAt.push(fake.env.now() - start);
    const answer = answers.length > 1 ? answers.shift() : answers[0];
    if (answer === undefined) throw new Error("no answer");
    return answer(fake);
  });
  return { fake, client: createClient(fake.env), askedAt };
}

/** What a read rejects with while nothing answers, and when each try started, with `random` as the chance. */
const triedAt = async (random: number) => {
  const fake = fakePage();
  fake.page.random = random;
  const start = fake.env.now();
  const tried: number[] = [];
  const client = createClient({
    ...fake.env,
    fetch: () => {
      tried.push(fake.env.now() - start);
      return Promise.reject(new TypeError("fetch failed"));
    },
  });
  const problem = problemOf(client.get("/v1/a", HealthStatus));
  await pass(fake, 10_000);
  return [await problem, tried];
};

/** The most the tests here read. */
const MOST = { text: 8, picture: 16 };

/** What `client.file` gives of a body of `parts`. */
const fileOf = (...parts: readonly (string | readonly number[])[]) => {
  const body = new Blob(parts.map((p) => (typeof p === "string" ? p : Uint8Array.from(p))));
  return reader(() => new Response(body)).client.file("/v1/a", MOST);
};

const PNG = [[0x89], "PNG\r\n", [0x1a], "\n"];
const kindOf = (held: FileContent) =>
  held.is === "picture" ? [held.blob.type, held.blob.size] : held.is;

describe("a file", () => {
  it("is given whole up to the most asked for, and not at all past it", async () => {
    expect(await Promise.all([fileOf("12345678"), fileOf("123456789"), fileOf()])).toEqual([
      { is: "text", text: "12345678" },
      { is: "too-large" },
      { is: "text", text: "" },
    ]);
  });

  it("is only UTF-8 with no NUL, a character split between two parts too", async () => {
    const split = new ReadableStream({
      start(controller) {
        for (const bytes of [[0xc3], [0xab, 0x21]]) controller.enqueue(Uint8Array.from(bytes));
        controller.close();
      },
    });
    const { client } = reader(() => new Response(split));
    expect(
      await Promise.all([
        client.file("/v1/a", MOST),
        fileOf([0xff, 0xfe, 0x41]),
        fileOf([0xc3]),
        fileOf("a\0b"),
      ]),
    ).toEqual([
      { is: "text", text: "ë!" },
      { is: "neither" },
      { is: "neither" },
      { is: "neither" },
    ]);
  });

  it("is a picture by its first bytes, however they come, and may then be larger than a text", async () => {
    const asked = [
      fileOf(...PNG, "12345678"),
      fileOf([0xff, 0xd8, 0xff]),
      fileOf("GIF89a"),
      fileOf("RIFF\n\0\0\0WEBP"),
      fileOf("RIFF\n\0\0\0WAVE"),
      fileOf(...PNG, "123456789"),
      fileOf(" GIF89a"),
    ];
    expect((await Promise.all(asked)).map(kindOf)).toEqual([
      ["image/png", 16],
      ["image/jpeg", 3],
      ["image/gif", 6],
      ["image/webp", 12],
      "too-large",
      "too-large",
      "text",
    ]);
  });

  it("stops reading once it is past the most, however much more there is", async () => {
    let given = 0;
    let isStopped = false;
    const endless = new ReadableStream({
      pull(controller) {
        given += 4;
        controller.enqueue(new Uint8Array(4));
      },
      cancel() {
        isStopped = true;
      },
    });
    const { client } = reader(() => new Response(endless));
    expect(await client.file("/v1/a", MOST)).toEqual({ is: "too-large" });
    expect([isStopped, given < 64]).toEqual([true, true]);
  });

  it("is refused in the daemon's words", async () => {
    const { client } = reader(() =>
      Response.json(
        { error: "forbidden", message: "someone else could change it" },
        { status: 403 },
      ),
    );
    await expect(client.file("/v1/a", MOST)).rejects.toThrow("someone else could change it");
  });
});

describe("a read", () => {
  it("is tried again no sooner than it says, and gives the answer it then gets", async () => {
    const { fake, client, askedAt } = reader(tooLate, tooLate, () => Response.json("ok"));
    const read = client.get("/v1/a", HealthStatus);
    await pass(fake, 10_000);
    expect([await read, askedAt]).toEqual(["ok", [0, 1_000, 2_000]]);
  });

  it("fails in the daemon's words once the last try there is time for is refused too", async () => {
    const { fake, client, askedAt } = reader(tooLate);
    fake.page.random = 1;
    const problem = problemOf(client.get("/v1/a", HealthStatus));
    await pass(fake, 30_000);
    expect([await problem, askedAt]).toEqual([
      { code: "unavailable", message: UNSURE, retryable: true },
      [0, 1_250, 2_500, 4_750],
    ]);
  });

  it("starts no try past 8 s, however long each refusal takes", async () => {
    const { fake, client, askedAt } = reader((page) => {
      page.sleep(2_000);
      return tooLate();
    });
    const problem = problemOf(client.get("/v1/a", HealthStatus));
    await pass(fake, 30_000);
    expect([await problem, askedAt]).toEqual([
      expect.objectContaining({ message: UNSURE }),
      [0, 3_000, 6_000],
    ]);
  });

  it("is asked once of a daemon that doesn't say to try later, and keeps its words", async () => {
    const { fake, client, askedAt } = reader(() =>
      Response.json({ error: "unavailable", message: "it exited with 1" }, { status: 503 }),
    );
    const problem = problemOf(client.get("/v1/a", HealthStatus));
    await pass(fake, 10_000);
    expect([await problem, askedAt]).toEqual([
      expect.objectContaining({ message: "it exited with 1" }),
      [0],
    ]);
  });

  it("is asked once if it is asked to be, though told to try again", async () => {
    const { fake, client, askedAt } = reader(tooLate);
    const problem = problemOf(client.get("/v1/a", HealthStatus, { once: true }));
    await pass(fake, 10_000);
    expect([await problem, askedAt]).toEqual([expect.objectContaining({ message: UNSURE }), [0]]);
  });

  it("is tried again after growing pauses, each longer by chance, while nothing answers", async () => {
    expect([await triedAt(0), await triedAt(1)]).toEqual([
      [UNREACHABLE, [0, 500, 1_500, 3_500, 7_500]],
      [UNREACHABLE, [0, 750, 2_000, 4_250]],
    ]);
  });

  it("is tried again while the daemon can't be reached, as when it restarts", async () => {
    const fake = fakePage();
    const read = createClient(fake.env).get("/v1/a", HealthStatus);
    await pass(fake, 1_000);
    fake.page.routes.set("/v1/a", () => Response.json("ok"));
    await pass(fake, 1_000);
    expect(await read).toBe("ok");
  });

  it("is asked no more once its signal aborts between tries, and rejects with its reason", async () => {
    const { fake, client, askedAt } = reader(tooLate);
    const leaving = new AbortController();
    const problem = problemOf(client.get("/v1/a", HealthStatus, { signal: leaving.signal }));
    await settle();
    const waiting = fake.timers();
    leaving.abort("left");
    const got = await problem;
    const left = fake.timers();
    await pass(fake, 10_000);
    expect({ got, waiting, left, askedAt }).toEqual({
      got: "left",
      waiting: 1,
      left: 0,
      askedAt: [0],
    });
  });

  it.each([1, 5])(
    "is given up at once when its signal aborts during try %i of 5, as no failure of the daemon's",
    async (last) => {
      const fake = fakePage();
      const hanging = Promise.withResolvers<Response>();
      const answers = [...Array.from({ length: last - 1 }, tooLate), hanging.promise];
      const leaving = new AbortController();
      leaving.signal.addEventListener("abort", () => hanging.reject(new TypeError("aborted")));
      const client = createClient({
        ...fake.env,
        fetch: inTurn(answers),
      });
      const problem = problemOf(client.get("/v1/a", HealthStatus, { signal: leaving.signal }));
      await pass(fake, 8_000);
      const left = answers.length;
      leaving.abort("left");
      expect([left, await problem, fake.timers()]).toEqual([0, "left", 0]);
    },
  );

  it("is asked no more once the client stops", async () => {
    const { fake, client, askedAt } = reader(tooLate);
    client.start();
    const problem = problemOf(client.get("/v1/a", HealthStatus));
    await settle();
    client.stop();
    const timers = fake.timers();
    await problem;
    await pass(fake, 10_000);
    expect([timers, askedAt]).toEqual([0, [0]]);
  });
});

describe("createClient's requests", () => {
  it("sends an action once, and keeps the daemon's words when it says to try again", async () => {
    const { fake, client, askedAt } = reader(tooLate);
    const problem = problemOf(client.act("/v1/a", {}, "key", HealthStatus));
    await pass(fake, 10_000);
    expect([await problem, askedAt]).toEqual([
      { code: "unavailable", message: UNSURE, retryable: true },
      [0],
    ]);
  });

  it("asks the daemon's health once as its socket opens, even if told to try again", async () => {
    const fake = fakePage(tooLate);
    const client = createClient(fake.env);
    client.start();
    fake.last().events.open();
    await pass(fake, 10_000);
    expect(fake.requests.map(({ path }) => path)).toEqual(["/v1/health"]);
  });

  it("reads a body through its schema, and turns each failure into a problem", async () => {
    const fake = fakePage();
    fake.page.routes.set("/v1/a", () => Response.json("ok"));
    fake.page.routes.set("/v1/b", () =>
      Response.json({ error: "not_found", message: "no such agent" }, { status: 404 }),
    );
    fake.page.routes.set("/v1/c", () => Response.json("sideways"));
    const client = createClient(fake.env);
    expect(await client.get("/v1/a", HealthStatus)).toBe("ok");
    const problems = Promise.all([
      problemOf(client.get("/v1/b", HealthStatus)),
      problemOf(client.get("/v1/c", HealthStatus)),
      problemOf(client.get("/v1/nowhere", HealthStatus)),
    ]);
    await pass(fake, 10_000);
    // Only the daemon that can't be reached is asked again.
    expect(fake.requests.filter(({ path }) => path !== "/v1/nowhere")).toHaveLength(3);
    expect(await problems).toEqual([
      { code: "not_found", message: "no such agent", retryable: false },
      {
        code: null,
        message: "the daemon answered in a form this page can't read",
        retryable: false,
      },
      UNREACHABLE,
    ]);
  });

  it("posts each action as JSON with the key its caller gives, the same on a retry", async () => {
    const fake = fakePage();
    fake.page.routes.set("/v1/act", () => Response.json("ok"));
    const client = createClient(fake.env);
    const [first, second] = [client.newKey(), client.newKey()];
    await client.act("/v1/act", { text: "yes" }, first, HealthStatus);
    await client.act("/v1/act", { text: "yes", idempotencyKey: "mine" }, first, HealthStatus);
    await client.act("/v1/act", { text: "no" }, second, HealthStatus);
    expect(fake.requests.map(({ init }) => [init?.method, init?.body])).toEqual([
      ["POST", JSON.stringify({ text: "yes", idempotencyKey: "key-1" })],
      ["POST", JSON.stringify({ text: "yes", idempotencyKey: "key-1" })],
      ["POST", JSON.stringify({ text: "no", idempotencyKey: "key-2" })],
    ]);
  });

  it("tells the unpaired listeners of a 401, and still rejects with the daemon's words", async () => {
    const fake = fakePage();
    fake.page.routes.set("/v1/a", () =>
      Response.json({ error: "unpaired", message: "pair this browser" }, { status: 401 }),
    );
    const client = createClient(fake.env);
    let told = 0;
    client.onUnpaired(() => told++);
    expect(await problemOf(client.get("/v1/a", HealthStatus))).toEqual({
      code: "unpaired",
      message: "pair this browser",
      retryable: false,
    });
    expect(told).toBe(1);
  });

  it("takes no other 401 for being unpaired, nor a pass that ran out", async () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    let told = 0;
    client.onUnpaired(() => told++);
    for (const answer of [
      () => Response.json({ error: "pass_expired", message: "ask again" }, { status: 401 }),
      () => new Response("a proxy's own sign-in", { status: 401 }),
    ]) {
      fake.page.routes.set("/v1/a", answer);
      await problemOf(client.get("/v1/a", HealthStatus));
    }
    expect(told).toBe(0);
  });

  it("asks for a file's ticket", async () => {
    const fake = fakePage();
    fake.page.routes.set("/v1/files/a.html", () => Response.json({ ticket: "t" }));
    expect(await createClient(fake.env).ticket("a.html")).toBe("t");
    expect(fake.requests.map(({ init }) => init?.method)).toEqual(["POST"]);
  });

  it("asks the daemon's health once a down period, when a socket closes on policy or never opens, to hear of a 401", async () => {
    const fake = fakePage(unpaired);
    const client = createClient(fake.env);
    let told = 0;
    client.onUnpaired(() => told++);
    client.start();
    fake.last().events.close(FAILED);
    await settle();
    fake.advance(OFTEN_MS);
    fake.last().events.close(FAILED);
    await settle();
    const down = told;
    fake.page.routes.set("/v1/health", () => healthOf(PAGE));
    fake.advance(OFTEN_MS);
    fake.last().events.open();
    fake.last().events.close(AWAY);
    await settle();
    const away = told;
    fake.advance(OFTEN_MS);
    fake.last().events.open();
    await settle();
    fake.page.routes.set("/v1/health", unpaired);
    fake.last().events.close(POLICY_CLOSE);
    await settle();
    expect([down, away, told]).toEqual([1, 1, 2]);
  });

  it("asks the daemon's health again while it can't be reached, and hears a 401 once it can", async () => {
    const fake = fakePage(unpaired);
    fake.page.routes.delete("/v1/health");
    const client = createClient(fake.env);
    let told = 0;
    client.onUnpaired(() => told++);
    client.start();
    fake.last().events.close(FAILED);
    await settle();
    fake.advance(OFTEN_MS);
    fake.page.routes.set("/v1/health", unpaired);
    fake.last().events.close(FAILED);
    await settle();
    expect(told).toBe(1);
  });
});

/** A started client whose browser the daemon refused, its socket down, and what it told since. */
async function refusedBrowser() {
  const fake = fakePage(unpaired);
  const client = createClient(fake.env);
  const told: string[] = [];
  client.onUnpaired(() => told.push("unpaired"));
  client.onPaired(() => told.push("paired"));
  client.onUp(() => told.push("up"));
  client.onDown(() => told.push("down"));
  client.start();
  fake.last().events.close(FAILED);
  await settle();
  told.length = 0;
  fake.page.routes.set("/v1/pairing", () =>
    Response.json({
      deviceId: `dev_${"0".repeat(12)}7${"0".repeat(3)}8${"0".repeat(15)}`,
      name: "Phone",
    }),
  );
  return { fake, client, told };
}

describe("createClient's pairing", () => {
  it("posts the code with no key, then opens a fresh socket without waiting for the next try", async () => {
    const { fake, client, told } = await refusedBrowser();
    const before = fake.sockets.length;
    await client.pair({ code: "ABCD-EFGH", name: "Phone" });
    const opened = fake.sockets.length - before;
    fake.last().events.open();
    const posted = fake.requests
      .filter(({ path }) => path === "/v1/pairing")
      .map(({ init }) => [init?.method, init?.body]);
    expect({ posted, opened, told }).toEqual({
      posted: [["POST", JSON.stringify({ code: "ABCD-EFGH", name: "Phone" })]],
      opened: 1,
      told: ["paired", "up"],
    });
  });

  it("opens no socket for a code the daemon refuses, and rejects with its words", async () => {
    const { fake, client, told } = await refusedBrowser();
    fake.page.routes.set("/v1/pairing", () =>
      Response.json({ error: "pairing_failed", message: "no such code" }, { status: 403 }),
    );
    const before = fake.sockets.length;
    const problem = await problemOf(client.pair({ code: "WRONG" }));
    expect({ problem, opened: fake.sockets.length - before, told }).toEqual({
      problem: { code: "pairing_failed", message: "no such code", retryable: false },
      opened: 0,
      told: [],
    });
  });

  it("tells again that this browser is unpaired when its fresh socket is refused too", async () => {
    const { fake, client, told } = await refusedBrowser();
    await client.pair({ code: "ABCD-EFGH" });
    fake.last().events.close(FAILED);
    await settle();
    expect(told).toEqual(["paired", "down", "unpaired"]);
  });

  it("replaces a socket still open, and never beats on the old one again", async () => {
    const { fake, client, told } = await refusedBrowser();
    fake.page.answers = true;
    fake.page.routes.set("/v1/health", () => healthOf(PAGE));
    fake.advance(FIRST_RETRY_MS);
    const old = fake.last();
    old.events.open();
    await client.pair({ code: "ABCD-EFGH" });
    const sent = old.sent.length;
    fake.last().events.open();
    fake.advance(VISIBILITY_HEARTBEAT_MS);
    expect({ closed: old.closed, more: old.sent.length - sent, told }).toEqual({
      closed: true,
      more: 0,
      told: ["up", "down", "paired", "up"],
    });
  });
});

describe("createClient's build check", () => {
  it("tells whether the daemon speaks another protocol at start and on each reconnect, and nothing when its health can't be read", async () => {
    let health = healthOf(PAGE);
    const fake = fakePage(() => health);
    const client = createClient(fake.env);
    const told: boolean[] = [];
    client.onAnotherBuild((another) => told.push(another));
    client.start();
    fake.last().events.open();
    await settle();
    const seen = [[...told]];
    for (const next of [
      healthOf("another"),
      new Response("starting", { status: 503 }),
      healthOf(PAGE),
    ]) {
      health = next;
      fake.last().events.close(AWAY);
      fake.advance(FIRST_RETRY_MS);
      fake.last().events.open();
      await settle();
      seen.push([...told]);
    }
    expect(seen).toEqual([[false], [false, true], [false, true], [false, true, false]]);
  });
});

/** What the client says over a connection for each of `builds`, for a page of the build `own`. */
async function saidOf(own: string | null, builds: readonly (string | undefined)[]) {
  let health = healthOf(PAGE);
  const fake = fakePage(() => health);
  const client = createClient({ ...fake.env, build: own });
  const said: unknown[] = [];
  client.onNewPage((build) => said.push(build));
  client.start();
  for (const build of builds) {
    health = healthOf(PAGE, undefined, undefined, build);
    fake.last().events.open();
    await settle();
    fake.last().events.close(AWAY);
    fake.advance(FIRST_RETRY_MS);
  }
  return said;
}

describe("createClient's word of the page the daemon serves", () => {
  it("names a build that isn't this page's, and none once it is, or the daemon names none", async () => {
    expect(await saidOf(BUILD, [BUILD, "next", undefined, "next", BUILD])).toEqual([
      null,
      "next",
      null,
      "next",
      null,
    ]);
  });

  it("names none to a page that is of no build itself", async () => {
    expect(await saidOf(null, ["next"])).toEqual([null]);
  });

  it("comes before word of another protocol, and both before it says it has checked", async () => {
    const fake = fakePage(() => healthOf("another", undefined, undefined, "next"));
    const client = createClient(fake.env);
    const said: string[] = [];
    client.onUp(() => said.push("up"));
    client.onNewPage(() => said.push("page"));
    client.onAnotherBuild(() => said.push("protocol"));
    client.onChecked(() => said.push("checked"));
    client.start();
    fake.last().events.open();
    await settle();
    fake.advance(CHECK_MS);
    expect(said).toEqual(["up", "page", "protocol", "checked"]);
  });

  it("says it has checked once a health that doesn't come was waited for, and of no socket gone since", async () => {
    const fake = fakePage();
    const env = { ...fake.env, fetch: () => new Promise<Response>(() => undefined) };
    const client = createClient(env);
    let checks = 0;
    client.onChecked(() => checks++);
    client.start();
    fake.last().events.open();
    fake.advance(CHECK_MS - 1);
    const seen = [checks];
    fake.advance(1);
    seen.push(checks);
    fake.last().events.close(AWAY);
    fake.advance(FIRST_RETRY_MS);
    fake.last().events.open();
    fake.last().events.close(AWAY);
    fake.advance(CHECK_MS);
    seen.push(checks);
    expect(seen).toEqual([0, 1, 1]);
  });
});

describe("createClient's word of where the daemon serves the app", () => {
  it("is given each time its health says it, and not where it doesn't", async () => {
    let health = healthOf(PAGE);
    const fake = fakePage(() => health);
    const client = createClient(fake.env);
    const told: string[] = [];
    client.onServed((address) => told.push(address));
    client.start();
    fake.last().events.open();
    await settle();
    expect(told).toEqual([]);
    health = healthOf(PAGE, "http://127.0.0.1:7900");
    fake.last().events.close(AWAY);
    fake.advance(FIRST_RETRY_MS);
    fake.last().events.open();
    await settle();
    expect(told).toEqual(["http://127.0.0.1:7900"]);
  });
});

describe("createClient's word of the daemon's computer", () => {
  it("is its name each time its health answers, and null once it says none", async () => {
    let health = healthOf(PAGE, undefined, "Mac");
    const fake = fakePage(() => health);
    const client = createClient(fake.env);
    const told: (string | null)[] = [];
    client.onComputer((name) => told.push(name));
    client.start();
    fake.last().events.open();
    await settle();
    health = healthOf(PAGE);
    fake.last().events.close(AWAY);
    fake.advance(FIRST_RETRY_MS);
    fake.last().events.open();
    await settle();
    expect(told).toEqual(["Mac", null]);
  });
});

describe("createClient's views socket", () => {
  it("sends visibility on open, then open and close frames, and nothing while down", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    client.start();
    client.open({ sub: 1, gen: 1, view: "needs_you", args: {} });
    fake.last().events.open();
    client.open({ sub: 2, gen: 3, view: "agent", args: { id: "a" } });
    client.close(2);
    expect(fake.last().path).toBe("/v1/views");
    expect(fake.last().sent).toEqual([
      PING,
      { type: "visibility", visible: true },
      { type: "open", sub: 2, gen: 3, view: "agent", args: { id: "a" } },
      { type: "close", sub: 2 },
    ]);
  });

  it("hands each frame it can read to the listener, and names the subscription of one it can't", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    const heard: ViewFrame[] = [];
    client.onFrame((frame) => heard.push(frame));
    client.start();
    fake.last().events.open();
    const changes = { type: "changes", sub: 1, gen: 2, at: 7, ops: [] };
    fake.last().events.message(JSON.stringify(changes));
    fake.last().events.message(JSON.stringify({ type: "changes", sub: 4, gen: 2 }));
    fake.last().events.message("{");
    expect(heard).toEqual([
      changes,
      { type: "unreadable", sub: 4 },
      { type: "unreadable", sub: null },
    ]);
  });

  it("drops a frame that comes before the socket opens", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    const heard: ViewFrame[] = [];
    client.onFrame((frame) => heard.push(frame));
    client.start();
    const changes = { type: "changes", sub: 1, gen: 2, at: 7, ops: [] };
    fake.last().events.message(JSON.stringify(changes));
    fake.last().events.open();
    fake.last().events.message(JSON.stringify(changes));
    expect(heard).toEqual([changes]);
  });

  it("asks whether the browser is still paired when told to, and says so when it isn't", async () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    const said: string[] = [];
    client.onUnpaired(() => said.push("unpaired"));
    client.start();
    fake.last().events.open();
    await settle();
    fake.page.routes.set("/v1/health", unpaired);
    client.checkPairing();
    await settle();
    expect(said).toEqual(["unpaired"]);
  });

  it("asks only once while the socket is down whether the browser is still paired", async () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    let told = 0;
    client.onUnpaired(() => told++);
    client.start();
    fake.last().events.open();
    fake.last().events.close(AWAY);
    await settle();
    fake.page.routes.set("/v1/health", unpaired);
    client.checkPairing();
    await settle();
    client.checkPairing();
    await settle();
    expect(told).toBe(1);
  });

  it("sends visibility as the page is shown or hidden, and as a heartbeat while it is shown", () => {
    const fake = fakePage();
    fake.page.answers = true;
    const client = createClient(fake.env);
    client.start();
    fake.last().events.open();
    fake.show(false);
    fake.advance(VISIBILITY_HEARTBEAT_MS);
    fake.show(true);
    fake.advance(VISIBILITY_HEARTBEAT_MS);
    const sent = fake.last().sent.filter((frame) => !isPing(frame));
    expect(sent).toEqual([
      { type: "visibility", visible: true },
      { type: "visibility", visible: false },
      { type: "visibility", visible: true },
      { type: "visibility", visible: true },
    ]);
  });
});

/** A page whose stream is open, and what it said of its sight since. */
const hiddenPage = () => {
  const fake = fakePage();
  fake.page.answers = true;
  createClient(fake.env).start();
  fake.last().events.open();
  /** What was said of its sight since the last look. */
  const said = () =>
    fake
      .last()
      .sent.splice(0)
      .filter((frame) => !isPing(frame));
  said();
  return { ...fake, said };
};

describe("createClient's page hidden in the desktop app", () => {
  const IN_SIGHT = { type: "visibility", visible: true };
  const OUT_OF_SIGHT = { type: "visibility", visible: false };

  it("says it is in sight each time the app says that the person is at it, until the app says no", () => {
    const page = hiddenPage();
    page.show(false);
    expect(page.said()).toEqual([OUT_OF_SIGHT]);
    page.attend(true);
    page.attend(true);
    expect(page.said()).toEqual([IN_SIGHT, IN_SIGHT]);
    page.attend(false);
    expect(page.said()).toEqual([OUT_OF_SIGHT]);
  });

  it("is never out of sight as the person turns to another computer", () => {
    const page = hiddenPage();
    page.attend(true);
    expect(page.said()).toEqual([]);
    page.show(false);
    expect(page.said()).toEqual([IN_SIGHT]);
  });

  it("goes by itself again once it was shown, or a minute after the app's last word", () => {
    const page = hiddenPage();
    page.attend(true);
    page.show(false);
    page.show(true);
    expect(page.said()).toEqual([IN_SIGHT, IN_SIGHT]);
    page.show(false);
    expect(page.said()).toEqual([OUT_OF_SIGHT]);
    page.attend(true);
    page.advance(2 * VISIBILITY_HEARTBEAT_MS);
    page.said();
    page.show(false);
    expect(page.said()).toEqual([OUT_OF_SIGHT]);
  });

  it("asks and tells no more by itself than any page out of sight", () => {
    const page = hiddenPage();
    page.show(false);
    page.said();
    page.attend(true);
    expect(page.said()).toEqual([IN_SIGHT]);
    page.advance(VISIBILITY_HEARTBEAT_MS);
    expect(page.last().sent).toEqual([]);
  });
});

describe("createClient's reconnect", () => {
  it("tries every second for half a minute, every few for five, then backs off to 30 s, and starts over once up for a while", () => {
    const fake = fakePage();
    fake.page.answers = true;
    const client = createClient(fake.env);
    const events: string[] = [];
    client.onUp(() => events.push("up"));
    client.onDown(() => events.push("down"));
    client.start();
    /** How long the client waits for the next socket after this one closes. */
    const waitAfterClose = () => {
      const before = fake.sockets.length;
      fake.last().events.close(FAILED);
      let waited = 0;
      while (fake.sockets.length === before) {
        fake.advance(100);
        waited += 100;
      }
      return waited;
    };
    const waits = Array.from({ length: 103 }, waitAfterClose);
    fake.last().events.open();
    const briefly = waitAfterClose();
    fake.last().events.open();
    fake.advance(STEADY_MS);
    const steadily = waitAfterClose();
    expect([waits, briefly, steadily, events]).toEqual([
      [
        500,
        ...Array.from({ length: 30 }, () => OFTEN_MS),
        2000,
        ...Array.from({ length: 67 }, () => SEEN_MS),
        8000,
        16000,
        LAST_RETRY_MS,
        LAST_RETRY_MS,
      ],
      OFTEN_MS,
      FIRST_RETRY_MS,
      ["down", "up", "down", "up", "down"],
    ]);
  });

  it("says down once when the first socket never opens, and again only after it was up", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    const events: string[] = [];
    client.onUp(() => events.push("up"));
    client.onDown(() => events.push("down"));
    client.start();
    for (let attempt = 0; attempt < 3; attempt++) {
      fake.last().events.close(FAILED);
      fake.advance(OFTEN_MS);
    }
    fake.last().events.open();
    fake.last().events.close(FAILED);
    fake.advance(OFTEN_MS);
    fake.last().events.close(FAILED);
    expect(events).toEqual(["down", "up", "down"]);
  });

  it("keeps backing off when a socket drops before it was up for a while", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    client.start();
    fake.last().events.open();
    fake.advance(STEADY_MS / 10);
    fake.show(false);
    const waits: number[] = [];
    for (let attempt = 0; attempt < 6; attempt++) {
      const before = fake.sockets.length;
      fake.last().events.close(FAILED);
      let waited = 0;
      while (fake.sockets.length === before) {
        fake.advance(100);
        waited += 100;
      }
      waits.push(waited);
      fake.last().events.open();
      fake.advance(STEADY_MS / 10);
    }
    expect(waits).toEqual([500, 1000, 2000, 4000, 8000, 16000]);
  });

  it("is back within a second of each drop while the page is shown, however often it drops", () => {
    const fake = fakePage();
    fake.page.answers = true;
    createClient(fake.env).start();
    const counts = Array.from({ length: 60 }, () => {
      fake.last().events.open();
      fake.advance(STEADY_MS - 1);
      const before = fake.sockets.length;
      fake.last().events.close(AWAY);
      fake.advance(OFTEN_MS);
      return fake.sockets.length - before;
    });
    expect(new Set(counts)).toEqual(new Set([1]));
  });

  it("tries less and less often once the daemon said this browser isn't paired", async () => {
    const { fake } = await refusedBrowser();
    fake.advance(SEEN_FOR_MS);
    expect(fake.sockets.length).toBeLessThan(20);
  });

  it("gives a socket its whole time to open after the pass it waited for", () => {
    const fake = fakePage();
    fake.page.waitsForPass = true;
    createClient(fake.env).start();
    fake.advance(ANSWER_MS * 3);
    fake.last().events.begin();
    fake.advance(ANSWER_MS - 1);
    const waiting = fake.sockets.length;
    fake.advance(1);
    expect([waiting, fake.at(0).closed, fake.sockets.length]).toEqual([1, true, 2]);
  });

  it("tries a socket the daemon closed on purpose less and less often, unlike one that failed", () => {
    const waits = [POLICY_CLOSE, FAILED].map((code) => {
      const fake = fakePage();
      createClient(fake.env).start();
      return Array.from({ length: 4 }, () => {
        const before = fake.sockets.length;
        fake.last().events.close(code);
        let waited = 0;
        while (fake.sockets.length === before) {
          fake.advance(100);
          waited += 100;
        }
        return waited;
      });
    });
    expect(waits).toEqual([
      [500, 1000, 2000, 4000],
      [500, 1000, 1000, 1000],
    ]);
  });

  it("starts its backoff again from 500 ms when started again", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    client.start();
    for (let attempt = 0; attempt < 4; attempt++) {
      fake.last().events.close(FAILED);
      fake.advance(LAST_RETRY_MS);
    }
    client.stop();
    client.start();
    fake.last().events.close(FAILED);
    const before = fake.sockets.length;
    fake.advance(FIRST_RETRY_MS);
    expect(fake.sockets.length - before).toBe(1);
  });

  it("tries again from 500 ms after the device comes online, however long the backoff had grown", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    client.start();
    for (let attempt = 0; attempt < 4; attempt++) {
      fake.last().events.close(FAILED);
      fake.advance(LAST_RETRY_MS);
    }
    fake.goOnline();
    fake.last().events.close(FAILED);
    const before = fake.sockets.length;
    fake.advance(FIRST_RETRY_MS);
    expect(fake.sockets.length - before).toBe(1);
  });

  it("tries at once when told to, and again from 500 ms however long the backoff had grown", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    client.start();
    for (let attempt = 0; attempt < 4; attempt++) {
      fake.last().events.close(FAILED);
      fake.advance(LAST_RETRY_MS);
    }
    fake.last().events.close(FAILED);
    const before = fake.sockets.length;
    client.tryNow();
    fake.last().events.close(FAILED);
    fake.advance(FIRST_RETRY_MS);
    expect(fake.sockets.length - before).toBe(2);
  });

  it("opens a socket in place of one that is up when told to try now", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    const told: string[] = [];
    client.onUp(() => told.push("up"));
    client.onDown(() => told.push("down"));
    client.start();
    fake.last().events.open();
    client.tryNow();
    fake.last().events.open();
    expect([told, fake.sockets.length]).toEqual([["up", "down", "up"], 2]);
  });

  it("tries at once when the device comes online or the page is shown, and not while up", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    client.start();
    fake.last().events.close(AWAY);
    fake.goOnline();
    expect(fake.sockets.length).toBe(2);
    fake.last().events.close(AWAY);
    fake.show(false);
    expect(fake.sockets.length).toBe(2);
    fake.show(true);
    expect(fake.sockets.length).toBe(3);
    fake.last().events.open();
    fake.goOnline();
    fake.show(true);
    expect([fake.sockets.length, fake.sockets.map((s) => s.closed)]).toEqual([
      3,
      [false, false, false],
    ]);
  });

  it("asks its socket when the machine slept with the page shown, and replaces one that is silent", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    const events: string[] = [];
    client.onUp(() => events.push("up"));
    client.onDown(() => events.push("down"));
    client.start();
    fake.last().events.open();
    fake.sleep(SLEPT_MS * 1.5);
    fake.advance(0);
    const asked = [fake.sockets.length, fake.last().sent.at(-1)];
    fake.advance(ANSWER_MS);
    const old = fake.at(0);
    old.events.close(AWAY);
    fake.last().events.open();
    expect([asked, fake.sockets.length, old.closed, events]).toEqual([
      [1, PING],
      2,
      true,
      ["up", "down", "up"],
    ]);
  });

  it("asks its socket as the page is shown, however short the absence, and replaces one that is silent", () => {
    const counts = [0, 10_000, 3_600_000].map((away) => {
      const fake = fakePage();
      createClient(fake.env).start();
      fake.last().events.open();
      fake.show(false);
      fake.sleep(away);
      fake.show(true);
      const asked = fake.last().sent.at(-1);
      fake.advance(ANSWER_MS);
      return [asked, fake.sockets.length, fake.at(0).closed];
    });
    expect(counts).toEqual(Array.from({ length: 3 }, () => [PING, 2, true]));
  });

  it("keeps a socket that answers, telling no one, however long the page was away", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    const told: unknown[] = [];
    client.onDown(() => told.push("down"));
    client.onFrame((frame) => told.push(frame));
    client.start();
    fake.last().events.open();
    fake.show(false);
    fake.sleep(3_600_000);
    fake.show(true);
    fake.last().events.message(JSON.stringify({ type: "pong" }));
    fake.advance(ANSWER_MS * 2);
    expect([fake.sockets.length, told]).toEqual([1, []]);
  });

  it("opens another at once when its socket closes as it is asked", () => {
    const fake = fakePage();
    createClient(fake.env).start();
    fake.last().events.open();
    fake.show(false);
    fake.show(true);
    fake.last().events.close(FAILED);
    expect(fake.sockets.length).toBe(2);
  });

  it("gives up a socket that gets no answer as it opens, and tries again", () => {
    const fake = fakePage();
    createClient(fake.env).start();
    fake.advance(ANSWER_MS);
    expect([fake.sockets.length, fake.at(0).closed, fake.last().closed]).toEqual([2, true, false]);
  });

  it("ignores what a socket it replaced says afterwards", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    const events: string[] = [];
    const heard: ViewFrame[] = [];
    client.onUp(() => events.push("up"));
    client.onDown(() => events.push("down"));
    client.onFrame((frame) => heard.push(frame));
    client.start();
    const old = fake.last();
    old.events.close(FAILED);
    fake.goOnline();
    old.events.open();
    old.events.message(JSON.stringify({ type: "changes", sub: 1, gen: 2, at: 7, ops: [] }));
    old.events.close(AWAY);
    fake.advance(ANSWER_MS - 1);
    expect([fake.sockets.length, events, heard, client.isUp()]).toEqual([2, ["down"], [], false]);
  });

  it("tells no listener of a request that answers once it was stopped", async () => {
    const fake = fakePage(() => healthOf("another"));
    fake.page.routes.set("/v1/a", () =>
      Response.json({ error: "unpaired", message: "pair this browser" }, { status: 401 }),
    );
    const client = createClient(fake.env);
    let told = 0;
    client.onUnpaired(() => told++);
    client.onAnotherBuild(() => told++);
    client.start();
    fake.last().events.open();
    const pending = problemOf(client.get("/v1/a", HealthStatus));
    client.stop();
    await pending;
    await settle();
    expect(told).toBe(0);
  });

  it("stops every timer and closes the socket when stopped", () => {
    const fake = fakePage();
    const client = createClient(fake.env);
    let downs = 0;
    client.onDown(() => downs++);
    client.start();
    fake.last().events.open();
    client.stop();
    fake.last().events.close(AWAY);
    fake.goOnline();
    fake.advance(LAST_RETRY_MS * 2);
    expect([fake.timers(), fake.sockets.length, fake.last().closed, downs, client.isUp()]).toEqual([
      0,
      1,
      true,
      1,
      false,
    ]);
  });
});
