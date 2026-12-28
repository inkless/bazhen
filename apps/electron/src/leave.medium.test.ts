import { type RequestListener, createServer } from "node:http";
import { afterEach, describe, expect, it } from "vitest";
import { ANSWER_MAX } from "./ask.ts";
import { leave } from "./leave.ts";

const ends: (() => void)[] = [];
afterEach(() => {
  for (const end of ends.splice(0)) end();
});

/** A server that answers as `answers` does, and what it was asked. */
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
const outcome = (left: Promise<void>) =>
  left.then(
    () => "left",
    (error: unknown) => String(error),
  );

describe("leaving another computer", () => {
  it("takes the device this app is there off the list", async () => {
    const { origin, asked } = await serve((_asked, answer) =>
      answer.end(JSON.stringify({ devices: [], thisDevice: "dev_/1" })),
    );
    expect(await outcome(leave(origin, "pass"))).toBe("left");
    expect(asked).toEqual([
      "GET /v1/devices Bearer pass",
      "POST /v1/devices/dev_%2F1/revoke Bearer pass",
    ]);
  });

  it("asks nothing of an address that it is sent on to", async () => {
    const other = await serve((_asked, answer) => answer.end("{}"));
    const { origin } = await serve((_asked, answer) =>
      answer.writeHead(307, { location: `${other.origin}/planted` }).end(),
    );
    expect(await outcome(leave(origin, "pass"))).toBe("Error: the answer is 307");
    expect(other.asked).toEqual([]);
  });

  it("reads no answer to its end that is longer than any list", async () => {
    const { origin, asked } = await serve((_asked, answer) =>
      answer.end(JSON.stringify({ thisDevice: "dev_1", more: "x".repeat(ANSWER_MAX) })),
    );
    expect(await outcome(leave(origin, "pass"))).toBe("Error: the answer is too long");
    expect(asked).toHaveLength(1);
  });
});
