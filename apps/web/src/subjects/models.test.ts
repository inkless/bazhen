// @vitest-environment happy-dom
import type { HarnessId } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { useModelLists } from "./models.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const model = (id: string) => ({ id, name: id.toUpperCase(), description: null });

/** Asks for the models of each of `harnesses` in turn, answered by `replies` in order. */
async function askEach(replies: Promise<unknown>[], ...harnesses: HarnessId[]) {
  const fake = fakeSubjects(() => replies.shift());
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: ReturnType<typeof useModelLists>[] = [];
  const Probe = ({ isWanted }: { isWanted: boolean }) => {
    seen.push(useModelLists(isWanted));
    return null;
  };
  const want = (isWanted: boolean) =>
    act(() => root.render(createElement(fake.Provide, null, createElement(Probe, { isWanted }))));
  want(true);
  const ask = (harness: HarnessId) => act(async () => seen.at(-1)?.ask(harness));
  for (const harness of harnesses) await ask(harness);
  return {
    want,
    ask,
    of: (harness: HarnessId) => seen.at(-1)?.of(harness),
    reads: fake.reads,
    asked: () => fake.sent.flatMap((s) => (s.type === "get" ? s.path : [])),
  };
}

const CLAUDE = "/v1/harnesses/claude-code/models";
const CODEX = "/v1/harnesses/codex/models";

describe("useModelLists", () => {
  it("gives each harness's models in its own order, however late another's come", async () => {
    const late = Promise.withResolvers<unknown>();
    const codex = Promise.resolve({ models: [model("mini"), model("gpt")] });
    const lists = await askEach([late.promise, codex], "claude-code", "codex");
    await act(async () => late.resolve({ models: [model("sonnet"), model("opus")] }));
    expect([lists.of("claude-code"), lists.of("codex")]).toEqual([
      { status: "ready", models: [model("sonnet"), model("opus")] },
      { status: "ready", models: [model("mini"), model("gpt")] },
    ]);
  });

  it("asks a harness once, while it is being asked and once it has answered", async () => {
    const replies = [new Promise(() => undefined), Promise.resolve({ models: [] })];
    const lists = await askEach(replies, "claude-code", "codex", "claude-code", "codex");
    expect(lists.asked()).toEqual([CLAUDE, CODEX]);
  });

  it("stops its reads once its screen is left", async () => {
    const { reads } = await askEach([new Promise(() => undefined)], "codex");
    const before = reads.map((read) => read?.signal?.aborted);
    act(() => roots.pop()?.unmount());
    expect([before, reads.map((read) => read?.signal?.aborted)]).toEqual([[false], [true]]);
  });

  it("stops what it reads while not wanted, and asks for that alone again", async () => {
    const answered = () => Promise.resolve({ models: [model("opus")] });
    const lists = await askEach(
      [new Promise(() => undefined), answered(), answered()],
      "claude-code",
      "codex",
    );
    lists.want(false);
    const stopped = lists.reads.map((read) => read?.signal?.aborted);
    lists.want(true);
    await lists.ask("claude-code");
    await lists.ask("codex");
    expect([stopped, lists.asked(), lists.of("claude-code")]).toEqual([
      [true, false],
      [CLAUDE, CODEX, CLAUDE],
      { status: "ready", models: [model("opus")] },
    ]);
  });

  it("says why a harness can't list its models, and asks it again", async () => {
    const failed = Promise.reject(new Error("it exited with 1"));
    const once = await askEach([failed], "claude-code");
    const answered = Promise.resolve({ models: [model("opus")] });
    const failedToo = Promise.reject(new Error("it exited with 1"));
    const twice = await askEach([failedToo, answered], "claude-code", "claude-code");
    expect([once.of("claude-code"), twice.of("claude-code")]).toEqual([
      { status: "failed", error: new Error("it exited with 1") },
      { status: "ready", models: [model("opus")] },
    ]);
  });
});
