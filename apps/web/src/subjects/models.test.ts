// @vitest-environment happy-dom
import type { HarnessId } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { useModels } from "./models.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const model = (id: string) => ({ id, name: id.toUpperCase(), description: null });

/** Asks for the models of each of `harnesses` in turn, answered by `replies` in order. */
function mount(replies: Promise<unknown>[]) {
  const fake = fakeSubjects(() => replies.shift());
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: ReturnType<typeof useModels>[] = [];
  const Probe = ({ harness }: { harness: HarnessId }) => {
    seen.push(useModels(harness));
    return null;
  };
  const draw = (harness: HarnessId) =>
    act(async () =>
      root.render(createElement(fake.Provide, null, createElement(Probe, { harness }))),
    );
  return { seen, draw };
}

describe("useModels", () => {
  it("gives the harness's models in its own order", async () => {
    const page = mount([Promise.resolve({ models: [model("sonnet"), model("opus")] })]);
    await page.draw("claude-code");
    expect(page.seen.at(-1)).toEqual({
      status: "ready",
      models: [model("sonnet"), model("opus")],
    });
  });

  it("gives none of another harness's models, however late they come", async () => {
    const late = Promise.withResolvers<unknown>();
    const page = mount([late.promise, Promise.resolve({ models: [model("gpt")] })]);
    await page.draw("claude-code");
    await page.draw("codex");
    await act(async () => late.resolve({ models: [model("opus")] }));
    expect(page.seen.at(-1)).toEqual({ status: "ready", models: [model("gpt")] });
  });

  it("says why a harness can't list its models", async () => {
    const page = mount([Promise.reject(new Error("it exited with 1"))]);
    await page.draw("claude-code");
    expect(page.seen.at(-1)).toEqual({ status: "failed", error: new Error("it exited with 1") });
  });
});
