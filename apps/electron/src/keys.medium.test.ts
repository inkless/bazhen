import { type RequestListener, createServer } from "node:http";
import { afterEach, describe, expect, it } from "vitest";
import { ASK_AGAIN_MS, keysOf } from "./keys.ts";

const ends: (() => void)[] = [];
afterEach(() => {
  for (const end of ends.splice(0)) end();
});

/** A Bazhen that answers as `answers` does, and what it was asked. */
async function serve(answers: RequestListener) {
  const asked: string[] = [];
  const server = createServer((request, response) => {
    asked.push(`${request.method} ${request.url} ${request.headers.authorization}`);
    answers(request, response);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  ends.push(() => server.close());
  const at = server.address();
  if (at === null || typeof at === "string") throw new Error("the server has no port");
  return { origin: `http://127.0.0.1:${at.port}`, asked };
}

const bound = (...chords: unknown[]) => ({
  app: [{ action: "project.all", chords }],
  terminal: [],
  problems: [],
});

/** A clock a test moves. */
function clock() {
  let at = 0;
  return { now: () => at, pass: (ms: number) => void (at += ms) };
}

describe("the keys a page's Bazhen gives its actions", () => {
  it("are those of every action, asked for with the page's pass", async () => {
    const { origin, asked } = await serve((_asked, answer) =>
      answer.end(
        JSON.stringify({
          app: [...bound("mod+0").app, { action: "goto", chords: ["alt+k", "f1"] }],
        }),
      ),
    );
    const keys = keysOf(clock().now);
    const before = keys.given(origin);
    await keys.look(origin, "pass");
    expect([before, keys.given(origin), asked]).toEqual([
      [],
      ["mod+0", "alt+k", "f1"],
      ["GET /v1/keys Bearer pass"],
    ]);
  });

  it("are no other page's", async () => {
    const { origin } = await serve((_asked, answer) => answer.end(JSON.stringify(bound("mod+0"))));
    const keys = keysOf(clock().now);
    await keys.look(origin, "pass");
    expect(keys.given("http://127.0.0.1:1")).toEqual([]);
  });

  it("aren't asked for without a pass", async () => {
    const { origin, asked } = await serve((_asked, answer) => answer.end("{}"));
    await keysOf(clock().now).look(origin, null);
    expect(asked).toEqual([]);
  });

  it("are asked for again only after a while, and are then what they are by now", async () => {
    let chord = "mod+0";
    const { origin, asked } = await serve((_asked, answer) =>
      answer.end(JSON.stringify(bound(chord))),
    );
    const { now, pass } = clock();
    const keys = keysOf(now);
    await keys.look(origin, "pass");
    chord = "mod+9";
    pass(ASK_AGAIN_MS - 1);
    await keys.look(origin, "pass");
    const soon = [keys.given(origin), asked.length];
    pass(1);
    await keys.look(origin, "pass");
    expect([soon, keys.given(origin), asked.length]).toEqual([[["mod+0"], 1], ["mod+9"], 2]);
  });

  it("are none once they can't be read, so the zoom has its own", async () => {
    let status = 200;
    const { origin } = await serve((_asked, answer) =>
      answer.writeHead(status).end(JSON.stringify(bound("mod+0"))),
    );
    const { now, pass } = clock();
    const keys = keysOf(now);
    await keys.look(origin, "pass");
    const read = keys.given(origin);
    status = 401;
    pass(ASK_AGAIN_MS);
    await keys.look(origin, "pass");
    expect([read, keys.given(origin)]).toEqual([["mod+0"], []]);
  });

  it("are asked for once at a time, however often the page comes", async () => {
    const waiting: (() => void)[] = [];
    const { origin, asked } = await serve((_asked, answer) => {
      waiting.push(() => answer.end(JSON.stringify(bound("mod+0"))));
    });
    const { now, pass } = clock();
    const keys = keysOf(now);
    const first = keys.look(origin, "pass");
    await expect.poll(() => waiting.length).toBe(1);
    pass(ASK_AGAIN_MS);
    await keys.look(origin, "pass");
    waiting[0]?.();
    await first;
    expect([asked.length, keys.given(origin)]).toEqual([1, ["mod+0"]]);
  });

  it.each(["", "[]", "null", `{"app":7}`, `{"app":[null,{"chords":"mod+0"}]}`])(
    "are none in an answer of another form: %s",
    async (said) => {
      const { origin } = await serve((_asked, answer) => answer.end(said));
      const keys = keysOf(clock().now);
      await keys.look(origin, "pass");
      expect(keys.given(origin)).toEqual([]);
    },
  );
});
