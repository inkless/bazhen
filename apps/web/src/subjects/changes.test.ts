// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { useChanges } from "./changes.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** Draws the changes of an agent that works or doesn't, and counts the reads of them. */
function agent() {
  const fake = fakeSubjects(() => ({ folder: "/lark", inRepository: true, repositories: [] }));
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  let last: ReturnType<typeof useChanges> | undefined;
  const Probe = ({ id, isWorking }: { id: string; isWorking: boolean }) => {
    last = useChanges(id, isWorking);
    return null;
  };
  const draw = (id: string, isWorking: boolean) =>
    act(async () =>
      root.render(createElement(fake.Provide, null, createElement(Probe, { id, isWorking }))),
    );
  const reads = () => fake.sent.flatMap((sent) => (sent.type === "get" ? [sent.path] : []));
  const does = (what: (changes: ReturnType<typeof useChanges>) => void) =>
    act(async () => {
      if (last !== undefined) what(last);
    });
  return { draw, reads, does, now: () => last };
}

const A = "/v1/agents/a/changes";
const B = "/v1/agents/b/changes";

describe("useChanges", () => {
  it("reads nothing of an agent whose changes were never shown", async () => {
    const { draw, reads } = agent();
    await draw("a", true);
    await draw("a", false);
    await draw("b", false);
    expect(reads()).toEqual([]);
  });

  it("reads them as they are shown, and not as they only change size or go", async () => {
    const { draw, reads, does, now } = agent();
    await draw("a", false);
    await does(({ show }) => show("half"));
    await does(({ show }) => show("full"));
    await does(({ show }) => show("hidden"));
    const once = reads();
    await does(({ show }) => show("half"));
    expect([once, reads(), now()?.data?.folder]).toEqual([[A], [A, A], "/lark"]);
  });

  it("reads them again when asked", async () => {
    const { draw, reads, does } = agent();
    await draw("a", false);
    await does(({ show }) => show("half"));
    await does(({ reload }) => reload());
    expect(reads()).toEqual([A, A]);
  });

  it("reads them again as the agent stops working, though they no longer show", async () => {
    const { draw, reads, does } = agent();
    await draw("a", false);
    await does(({ show }) => show("half"));
    await does(({ show }) => show("hidden"));
    await draw("a", true);
    const working = reads();
    await draw("a", false);
    expect([working, reads()]).toEqual([[A], [A, A]]);
  });

  it("keeps each agent's own, and reads one's again as the page comes back to it", async () => {
    const { draw, reads, does, now } = agent();
    await draw("a", true);
    await does(({ show }) => show("half"));
    await draw("b", false);
    const other = now()?.shown;
    await draw("a", true);
    expect([other, now()?.shown, reads()]).toEqual(["hidden", "half", [A, A]]);
    expect(reads()).not.toContain(B);
  });
});
