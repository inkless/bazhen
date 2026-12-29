// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { type Answering, usePageAnswers } from "./page-answers.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const PAGE = "tasks/T-1/a b.html";
const ANSWERING: Answering = {
  address: "tasks/T-1/a%20b.html",
  to: { id: wireId("agent", 1), label: "@LK-1" },
  sending: [
    { question: "Go?", shown: "a", pick: "No", words: "" },
    { question: "When?", shown: "b", pick: null, words: "later" },
  ],
  open: ["c"],
};

/** The answers to `PAGE`, each send answered by the next of `replies`. */
async function answering(...replies: (() => unknown)[]) {
  return drawnIn(fakeSubjects(() => replies.shift()?.()));
}

/** The answers to `PAGE` drawn over `fake`, as another view of it is. */
async function drawnIn(fake: ReturnType<typeof fakeSubjects>) {
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: ReturnType<typeof usePageAnswers>[] = [];
  const Probe = () => {
    seen.push(usePageAnswers(PAGE));
    return null;
  };
  const now = () => {
    const last = seen.at(-1);
    if (last === undefined) throw new Error("it isn't drawn");
    return last;
  };
  await act(async () => root.render(createElement(fake.Provide, null, createElement(Probe))));
  const send = (over: Partial<Answering> = {}) =>
    act(async () => {
      await now().send({ ...ANSWERING, ...over });
    });
  const give = (question: string, pick: string | null, words: string) => {
    const shown = ANSWERING.sending.find((one) => one.question === question)?.shown ?? "";
    return act(async () => now().give(question, { pick, words, shown }));
  };
  return { fake, now, send, give, sent: () => fake.sent.filter((one) => one.type === "act") };
}

const ARRIVED = () => ({ messageId: wireId("msg", 1) });
const refusal = (code: string) => () => {
  throw Object.assign(new Error("no"), { problem: { code, message: `it is ${code}` } });
};

describe("usePageAnswers", () => {
  it("sends what was picked or written alone, and keeps that it was sent in its place", async () => {
    const { now, send, give, sent } = await answering(ARRIVED);
    await give("Go?", "No", "");
    await give("When?", null, "later");
    await send();
    expect(sent()).toMatchObject([
      {
        path: "/v1/notebook-answers",
        body: {
          address: "tasks/T-1/a%20b.html",
          agentId: wireId("agent", 1),
          answers: [
            { shown: "a", pick: "No" },
            { shown: "b", words: "later" },
          ],
          open: ["c"],
        },
      },
    ]);
    expect([...now().given.keys()]).toEqual([]);
    expect([...now().sent.entries()]).toMatchObject([
      ["Go?", { shown: "a", to: "@LK-1" }],
      ["When?", { shown: "b", to: "@LK-1" }],
    ]);
  });

  it("keeps what wasn't sent, says why, and tries the same again under the same key", async () => {
    const { now, send, give, sent } = await answering(
      refusal("internal"),
      refusal("conflict"),
      ARRIVED,
    );
    await give("Go?", "No", "");
    await send();
    expect(now().last).toEqual({ status: "refused", why: "it is internal", isOther: false });
    await send();
    expect(now().last).toEqual({ status: "refused", why: "it is conflict", isOther: true });
    expect(now().given.get("Go?")).toEqual({ pick: "No", words: "", shown: "a" });
    await send({ open: [] });
    const [first, second, third] = sent().map((one) => Reflect.get(one, "key"));
    expect([second === first, third === first]).toEqual([true, false]);
    expect(now().last).toEqual({ status: "none" });
  });

  it("says that they may have arrived where no answer came, and tries again under the same key from another view", async () => {
    const { fake, now, send, sent } = await answering(() => {
      throw new Error("couldn't reach the daemon");
    }, ARRIVED);
    await send();
    expect(now().last).toEqual({ status: "unsure", why: "couldn't reach the daemon" });
    const other = await drawnIn(fake);
    await other.send();
    const [first, second] = sent().map((one) => Reflect.get(one, "key"));
    expect([second === first, now().last.status]).toEqual([true, "none"]);
  });

  it("sends once while a send is on its way", async () => {
    const reply = Promise.withResolvers<unknown>();
    const { fake, now, send, sent } = await answering(() => reply.promise);
    const first = now().send(ANSWERING);
    await send();
    const other = await drawnIn(fake);
    await other.send();
    reply.resolve(ARRIVED());
    await act(async () => {
      await first;
    });
    expect(sent()).toHaveLength(1);
  });
});
