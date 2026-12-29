import { type RequestListener, createServer } from "node:http";
import { afterEach, describe, expect, it } from "vitest";
import { ANSWER_MAX, ask } from "./ask.ts";

const ends: (() => void)[] = [];
afterEach(() => {
  for (const end of ends.splice(0)) end();
});

/** The address of a server that answers as `answers` does. */
async function serve(answers: RequestListener) {
  const server = createServer(answers);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  ends.push(() => server.close());
  const at = server.address();
  if (at === null || typeof at === "string") throw new Error("the server has no port");
  return `http://127.0.0.1:${at.port}`;
}

/** What asking a server that answers so comes to. */
const asked = async (answers: RequestListener) =>
  ask(await serve(answers), "/v1/keys", "GET", "pass").catch(String);

describe("asking a page's Bazhen", () => {
  it("shows the pass, and gives the answer whole", async () => {
    const requests: string[] = [];
    const said = await asked(({ headers, url }, answer) => {
      requests.push(`${url} ${headers.authorization}`);
      answer.write("in two ");
      answer.end("parts");
    });
    expect([requests, said]).toEqual([["/v1/keys Bearer pass"], "in two parts"]);
  });

  it("takes a yes with nothing to say", async () => {
    expect(await asked((_asked, answer) => answer.writeHead(204).end())).toBe("");
  });

  it("takes nothing but a yes, and goes nowhere else for one", async () => {
    const elsewhere = await serve((_asked, answer) => answer.end("planted"));
    const said = await asked((_asked, answer) =>
      answer.writeHead(302, { location: elsewhere }).end(),
    );
    expect(said).toBe("Error: the answer is 302");
  });

  it("reads no answer to its end that is too long", async () => {
    const said = await asked((_asked, answer) => answer.end("x".repeat(ANSWER_MAX + 1)));
    expect(said).toBe("Error: the answer is too long");
  });
});
