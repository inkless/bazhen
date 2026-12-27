// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { useAgentNames } from "./agent-names.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const id = (n: number) => wireId("agent", n);
const closed = (n: number) => ({ id: id(n), label: `@LK-${n} (00000${n})`, state: "closed" });

const namesIn = (said: ReturnType<typeof useAgentNames> | undefined) =>
  said === undefined || said.status === "loading" ? undefined : said.data;

/** What is said of the agents asked for, each by its number, as the ids change. */
function asking(...first: number[]) {
  const fake = fakeSubjects(() => undefined);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  let said: ReturnType<typeof useAgentNames> | undefined;
  const Probe = ({ ids }: { ids: readonly string[] }) => {
    said = useAgentNames(ids);
    return null;
  };
  const ask = (...ns: number[]) =>
    act(() =>
      root.render(createElement(fake.Provide, null, createElement(Probe, { ids: ns.map(id) }))),
    );
  ask(...first);
  const opens = () => fake.sent.flatMap((s) => (s.type === "open" ? [s] : []));
  /** Answers the view asked for last with `agents`. */
  const answer = (agents: { id: string }[]) =>
    act(() => fake.view(opens().at(-1)?.sub ?? 0, { fields: {}, lists: { agents } }));
  const labels = (...ns: number[]) =>
    ns.map((n) => {
      const name = namesIn(said)?.get(id(n));
      return name ? name.label : name;
    });
  return { ask, answer, labels, opens, status: () => said?.status };
}

describe("useAgentNames", () => {
  it("asks for each agent once, in one order whatever the order they come in", () => {
    const { ask, opens } = asking(2, 1, 2);
    ask(1, 2);
    expect(opens().map(({ view, args }) => [view, args])).toEqual([
      ["agent_names", { ids: [id(1), id(2)] }],
    ]);
  });

  it("tells an agent the daemon never had from one it can't read and one not answered for", () => {
    const { answer, labels, status } = asking(1, 2, 3);
    const before = [labels(1), status()];
    answer([closed(1), { id: id(3) }]);
    expect([before, labels(1, 2, 3, 4), status()]).toEqual([
      [[undefined], "loading"],
      ["@LK-1 (000001)", null, undefined, undefined],
      "ready",
    ]);
  });

  it("keeps the names it has while it asks for one more, of which it says nothing yet", () => {
    const { ask, answer, labels } = asking(1);
    answer([closed(1)]);
    ask(1, 2);
    const between = labels(1, 2);
    answer([closed(1), closed(2)]);
    expect([between, labels(1, 2)]).toEqual([
      ["@LK-1 (000001)", undefined],
      ["@LK-1 (000001)", "@LK-2 (000002)"],
    ]);
  });
});
