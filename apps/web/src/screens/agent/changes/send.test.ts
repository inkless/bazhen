import { describe, expect, it, vi } from "vitest";
import type { Comment } from "../../../subjects/comments.ts";
import { fakeSubjects } from "../../../subjects/subjects.fixture.ts";
import type { Said } from "../../../terminal/say-to-claude.ts";
import { type Ways, sendComments } from "./send.ts";

const MESSAGE = { first: "Please.", rest: "a.ts, line 1" };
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

const watching = (began: boolean) => ({ began: async () => began, stop: () => undefined });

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
    say: async () => "left",
    watchTurn: () => watching(true),
    whyNot: String,
    now: () => 5,
    ...over,
  };
  return { ways, taken, came: () => sends.of("a") };
}

describe("sendComments", () => {
  it.each(["mail", "prompt"] as const)(
    "takes out what was sent once it arrived by %s",
    async (by) => {
      const { ways, taken, came } = agent();
      await sendComments(ways, by, MESSAGE, COMMENTS);
      expect([taken, came()]).toEqual([[COMMENTS], { status: "sent", count: 1, at: 5 }]);
    },
  );

  it.each<Exclude<Said, "left">>(["occupied", "unseen", "unsure"])(
    "keeps the comments where the prompt is %s",
    async (said) => {
      const { ways, taken, came } = agent({ say: async () => said });
      await sendComments(ways, "prompt", MESSAGE, COMMENTS);
      expect([taken, came()]).toEqual([[], { status: said }]);
    },
  );

  it("isn't sure of a message that left the prompt and began no turn", async () => {
    const { ways, taken, came } = agent({ watchTurn: () => watching(false) });
    await sendComments(ways, "prompt", MESSAGE, COMMENTS);
    expect([taken, came()]).toEqual([[], { status: "unsure" }]);
  });

  it("watches for the turn from before it says anything", async () => {
    const order: string[] = [];
    const { ways } = agent({
      watchTurn: () => {
        order.push("watch");
        return { ...watching(true), stop: () => order.push("stop") };
      },
      say: async () => {
        order.push("say");
        return "left";
      },
    });
    await sendComments(ways, "prompt", MESSAGE, COMMENTS);
    expect(order).toEqual(["watch", "say", "stop"]);
  });

  it("tries the same words again under the same key, and others under a new one", async () => {
    const post = vi.fn<Ways["post"]>().mockRejectedValue("the daemon can't be reached");
    const { ways, taken, came } = agent({ post });
    await sendComments(ways, "mail", MESSAGE, COMMENTS);
    const refused = came();
    await sendComments(ways, "mail", MESSAGE, COMMENTS);
    await sendComments(ways, "mail", { ...MESSAGE, rest: "b.ts, line 1" }, COMMENTS);
    expect([refused, post.mock.calls.map(([, key]) => key), taken]).toEqual([
      {
        status: "refused",
        why: "the daemon can't be reached",
        key: "k1",
        body: "Please.\n\na.ts, line 1",
      },
      ["k1", "k1", "k2"],
      [],
    ]);
  });

  it("sends nothing while another send is on its way", async () => {
    const say = vi.fn<Ways["say"]>().mockResolvedValue("left");
    const { ways } = agent({ say });
    const first = sendComments(ways, "prompt", MESSAGE, COMMENTS);
    await sendComments(ways, "prompt", MESSAGE, COMMENTS);
    await first;
    expect(say.mock.calls.length).toBe(1);
  });

  it("is ready for another send after one that broke off, and watches no more", async () => {
    const stop = vi.fn<() => void>();
    const { ways, came } = agent({
      say: async () => Promise.reject(new Error("gone")),
      watchTurn: () => ({ ...watching(true), stop }),
    });
    const broke = await sendComments(ways, "prompt", MESSAGE, COMMENTS).catch(String);
    expect([broke, came(), ways.begin(), stop.mock.calls.length]).toEqual([
      "Error: gone",
      { status: "unsure" },
      true,
      1,
    ]);
  });
});
