// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import { useSend } from "./sends.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const ID = wireId("agent", 1);

const REFUSED = { status: "refused", why: "No.", key: "k", body: "" } as const;

it("hands the words to the agent's mailbox under the key given", async () => {
  const fake = fakeSubjects(() => ({ messageId: wireId("msg", 1), eventIds: [] }));
  const seen: ReturnType<typeof useSend>["act"][] = [];
  const Reads = () => {
    seen.push(useSend(ID).act);
    return null;
  };
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Reads))));
  expect(seen[0]).toBeDefined();
  await seen[0]?.post("Why?", "k1");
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
  act(() => seen["a"]?.act.end(REFUSED));
  const came = seen["a"]?.send;
  act(() => seen["a"]?.act.clear());
  expect([going, came, seen["a"]?.send, seen["b"]?.send]).toEqual([
    { status: "sending" },
    REFUSED,
    null,
    null,
  ]);
  act(() => root.unmount());
});
