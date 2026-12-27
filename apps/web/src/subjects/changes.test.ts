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

/** Draws the changes of an agent, and counts the reads of them. */
function agent() {
  const fake = fakeSubjects(() => ({ folder: "/lark", inRepository: true, repositories: [] }));
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  let last: ReturnType<typeof useChanges> | undefined;
  type Now = { id: string; isWorking?: boolean; isShown?: boolean };
  const Probe = ({ id, isWorking = false, isShown = false }: Now) => {
    last = useChanges(id, isWorking, isShown);
    return null;
  };
  const draw = (now: Now) =>
    act(async () => root.render(createElement(fake.Provide, null, createElement(Probe, now))));
  const reads = () => fake.sent.flatMap((sent) => (sent.type === "get" ? [sent.path] : []));
  const reload = () => act(async () => last?.reload());
  return { draw, reads, reload, now: () => last };
}

const A = "/v1/agents/a/changes";
const B = "/v1/agents/b/changes";

describe("useChanges", () => {
  it("reads nothing of an agent whose changes were never shown", async () => {
    const { draw, reads } = agent();
    await draw({ id: "a", isWorking: true });
    await draw({ id: "a" });
    await draw({ id: "b" });
    expect(reads()).toEqual([]);
  });

  it("reads them each time they are shown, and not as they go", async () => {
    const { draw, reads, now } = agent();
    await draw({ id: "a" });
    await draw({ id: "a", isShown: true });
    await draw({ id: "a" });
    const once = reads();
    await draw({ id: "a", isShown: true });
    expect([once, reads(), now()?.data?.folder]).toEqual([[A], [A, A], "/lark"]);
  });

  it("reads them again when asked", async () => {
    const { draw, reads, reload } = agent();
    await draw({ id: "a", isShown: true });
    await reload();
    expect(reads()).toEqual([A, A]);
  });

  it("reads them again as the agent stops working, though they no longer show", async () => {
    const { draw, reads } = agent();
    await draw({ id: "a", isShown: true });
    await draw({ id: "a", isWorking: true });
    const working = reads();
    await draw({ id: "a" });
    expect([working, reads()]).toEqual([[A], [A, A]]);
  });

  it("reads the next agent's where they still show, and one's again as the page comes back", async () => {
    const { draw, reads } = agent();
    await draw({ id: "a", isShown: true });
    await draw({ id: "b", isShown: true });
    await draw({ id: "c" });
    await draw({ id: "a" });
    expect(reads()).toEqual([A, B, A]);
  });
});
