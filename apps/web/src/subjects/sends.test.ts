// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import { useSend } from "./sends.ts";
import { useAgent } from "./agent.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const ID = wireId("agent", 1);

/** The agent's page as it does `value` since `second`. */
const doing = (value: string, second: number) => ({
  fields: { observedCount: 0, attentionCount: 0, shellCount: 0 },
  lists: {
    agent: [],
    live: [
      {
        id: ID,
        activity: {
          value,
          source: "native",
          confidence: 1,
          observedAt: `2026-12-26T10:00:0${second}.000Z`,
        },
        usage: null,
        listening: false,
        background: null,
      },
    ],
    shells: [],
    attention: [],
    observed: [],
  },
});

/** An agent on its page, doing `first`, and the sends to it. */
function sending(first: ReturnType<typeof doing>) {
  const fake = fakeSubjects(() => ({ messageId: wireId("msg", 1), eventIds: [] }));
  const seen: ReturnType<typeof useSend>["act"][] = [];
  const Reads = () => {
    useAgent(ID);
    seen.push(useSend(ID).act);
    return null;
  };
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Reads))));
  act(() => fake.view(1, first));
  const [sends] = seen;
  if (sends === undefined) throw new Error("nothing was drawn");
  return { fake, sends };
}

const SOON = { setTimeout: (run: () => void) => setTimeout(run, 0) };

it.each([
  ["it was working already", doing("working", 0), doing("working", 0), true],
  ["it starts to work", doing("idle", 0), doing("working", 1), true],
  ["it has worked and is done", doing("idle", 0), doing("idle", 1), true],
  ["nothing is told of it", doing("idle", 0), doing("idle", 0), false],
  ["it asks something", doing("idle", 0), doing("needs_approval", 1), false],
])("knows whether a turn began where %s", async (_, first, then, began) => {
  const { fake, sends } = sending(first);
  const turn = sends.watchTurn(SOON);
  act(() => fake.view(1, then));
  const is = await turn.began(5);
  turn.stop();
  expect(is).toBe(began);
});

it("hands the words to the agent's mailbox under the key given", async () => {
  const { fake, sends } = sending(doing("idle", 0));
  await sends.post("Why?", "k1");
  expect(fake.sent.at(-1)).toEqual({
    type: "act",
    path: `/v1/agents/${ID}/messages`,
    body: { body: "Why?" },
    key: "k1",
  });
});

it("shows what comes of an agent's send as it goes, and of no other's", () => {
  const { Provide } = fakeSubjects();
  const seen: Record<string, ReturnType<typeof useSend>> = {};
  const Reads = ({ id }: { id: string }) => {
    seen[id] = useSend(id);
    return null;
  };
  const root = createRoot(document.createElement("div"));
  act(() =>
    root.render(
      createElement(
        Provide,
        null,
        createElement(Reads, { id: "a" }),
        createElement(Reads, { id: "b" }),
      ),
    ),
  );
  act(() => void seen["a"]?.act.begin());
  const going = seen["a"]?.send;
  act(() => seen["a"]?.act.end({ status: "unseen" }));
  const came = seen["a"]?.send;
  act(() => seen["a"]?.act.clear());
  expect([going, came, seen["a"]?.send, seen["b"]?.send]).toEqual([
    { status: "sending" },
    { status: "unseen" },
    null,
    null,
  ]);
  act(() => root.unmount());
});
