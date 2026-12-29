// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { WEEK, spent } from "./spending.fixture.ts";
import { type SpendingAsked, useSpending } from "./spending.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const TODAY = { ...WEEK, total: spent(7), days: WEEK.days.slice(-1) };
const LOST = new Error("no answer");

/** Draws what asks for spending, each request answered by the next of `replies`, or refused with it. */
async function reader(...replies: unknown[]) {
  const fake = fakeSubjects(() => {
    const next = replies.shift();
    return next instanceof Error ? Promise.reject(next) : next;
  });
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  let read: ReturnType<typeof useSpending> | undefined;
  const Probe = (asked: SpendingAsked) => {
    read = useSpending(asked);
    return null;
  };
  const ask = (asked: SpendingAsked) =>
    act(async () => root.render(createElement(fake.Provide, null, createElement(Probe, asked))));
  await ask({ days: 7, project: null, limit: 10 });
  return {
    ask,
    up: () => act(async () => fake.up()),
    again: () => act(async () => read?.readAgain()),
    /** The total last read, and why the last read failed. */
    said: () => [read?.spending?.total.usdMicros, read?.failed?.why],
    paths: () => fake.sent.flatMap((one) => (one.type === "get" ? [one.path] : [])),
  };
}

describe("what agents spent", () => {
  it("is asked for the days, the project and as many agents as are drawn", async () => {
    const { ask, paths } = await reader(WEEK, WEEK, WEEK);
    await ask({ days: 30, project: "my app", limit: 500 });
    await ask({ days: 1, project: "", limit: 10 });
    expect(paths()).toEqual([
      "/v1/spending?days=7&limit=10",
      "/v1/spending?days=30&limit=500&project=my+app",
      "/v1/spending?days=1&limit=10&project=",
    ]);
  });

  it("stays as it was until what is asked next is read", async () => {
    const late = Promise.withResolvers<unknown>();
    const { ask, said } = await reader(WEEK, late.promise);
    await ask({ days: 1, project: null, limit: 10 });
    const before = said();
    await act(async () => late.resolve(TODAY));
    expect([before, said()]).toEqual([
      [428_400_000, undefined],
      [7_000_000, undefined],
    ]);
  });

  it("is kept when it can't be read again, but not for days it isn't of", async () => {
    const { ask, up, said } = await reader(WEEK, LOST, LOST);
    await up();
    const same = said();
    await ask({ days: 30, project: null, limit: 10 });
    expect([same, said()]).toEqual([
      [428_400_000, "no answer"],
      [undefined, "no answer"],
    ]);
  });

  it("is read again when asked to, after which nothing is said of the failure", async () => {
    const { again, said } = await reader(LOST, WEEK);
    const first = said();
    await again();
    expect([first, said()]).toEqual([
      [undefined, "no answer"],
      [428_400_000, undefined],
    ]);
  });
});
