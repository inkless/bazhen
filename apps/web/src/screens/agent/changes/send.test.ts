import { describe, expect, it, vi } from "vitest";
import type { Comment } from "../../../subjects/comments.ts";
import { fakeSubjects } from "../../../subjects/subjects.fixture.ts";
import { type Ways, sendComments } from "./send.ts";

const MESSAGE =
  "The person wrote these comments on your changes, in Bazhen. Please act on them.\n\na.ts, line 1";
const COMMENTS: readonly Comment[] = [
  {
    id: 1,
    text: "Why?",
    at: {
      repository: "/lark",
      path: "a.ts",
      first: { side: "additions", line: 1 },
      last: { side: "additions", line: 1 },
      quote: ["+a"],
      before: [],
      after: [],
      alike: { nth: 0, of: 1 },
    },
  },
];

/** An agent that a message reaches as `over` says, and by default at once. */
function agent(over: Partial<Ways> = {}) {
  const { sends } = fakeSubjects().stores;
  const taken: (readonly Comment[])[] = [];
  const keys = ["k1", "k2", "k3"];
  const ways: Ways = {
    begin: () => sends.begin("a"),
    end: (came) => sends.end("a", came),
    last: () => sends.of("a"),
    take: (sent) => taken.push(sent),
    post: async () => undefined,
    newKey: () => keys.shift() ?? "none left",
    whyNot: String,
    now: () => 5,
    ...over,
  };
  return { ways, taken, came: () => sends.of("a") };
}

describe("sendComments", () => {
  it("takes out what was sent once it arrived", async () => {
    const { ways, taken, came } = agent();
    await sendComments(ways, MESSAGE, COMMENTS);
    expect([taken, came()]).toEqual([[COMMENTS], { status: "sent", count: 1, at: 5 }]);
  });

  it("tries the same words again under the same key, and others under a new one", async () => {
    const post = vi.fn<Ways["post"]>().mockRejectedValue("the daemon can't be reached");
    const { ways, taken, came } = agent({ post });
    await sendComments(ways, MESSAGE, COMMENTS);
    const refused = came();
    await sendComments(ways, MESSAGE, COMMENTS);
    await sendComments(ways, `${MESSAGE} b.ts, line 1`, COMMENTS);
    expect([refused, post.mock.calls.map(([, key]) => key), taken]).toEqual([
      {
        status: "refused",
        why: "the daemon can't be reached",
        key: "k1",
        body: MESSAGE,
      },
      ["k1", "k1", "k2"],
      [],
    ]);
  });

  it("sends nothing while another send is on its way", async () => {
    const { promise, resolve } = Promise.withResolvers<void>();
    const post = vi.fn<Ways["post"]>().mockReturnValue(promise);
    const { ways } = agent({ post });
    const first = sendComments(ways, MESSAGE, COMMENTS);
    await sendComments(ways, MESSAGE, COMMENTS);
    resolve();
    await first;
    expect(post.mock.calls.length).toBe(1);
  });

  it("is ready for another send after one the daemon didn't take", async () => {
    const { ways, came } = agent({
      post: () => Promise.reject(new Error("gone")),
    });
    await sendComments(ways, MESSAGE, COMMENTS);
    expect([came(), ways.begin()]).toEqual([
      {
        status: "refused",
        why: "Error: gone",
        key: "k1",
        body: MESSAGE,
      },
      true,
    ]);
  });
});
