// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { type ReadLaunchers, useLaunchers } from "./launchers.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** An answer that names no launcher, told from others by its problem. */
const answer = (problem: string) => ({ launchers: [], problem });

/** An answer naming one launcher that runs `command`. */
const running = (command: string, digest: string) =>
  Promise.resolve({
    launchers: [
      {
        name: "gateway",
        harness: "claude-code",
        command: [command],
        models: [],
        started: "yes",
        digest: digest.repeat(64),
        problem: null,
      },
    ],
    problem: null,
  });

/** Draws what reads the launchers, each read answered by the next of `replies`. */
function reader(...replies: Promise<unknown>[]) {
  const fake = fakeSubjects(() => replies.shift());
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: ReadLaunchers[] = [];
  const again: (() => void)[] = [];
  const Probe = ({ isWanted, at }: { isWanted: boolean; at: number }) => {
    const { read, readAgain } = useLaunchers(isWanted, at);
    seen.push(read);
    again.push(readAgain);
    return null;
  };
  const draw = (isWanted: boolean, at = 1) =>
    act(async () =>
      root.render(createElement(fake.Provide, null, createElement(Probe, { isWanted, at }))),
    );
  const readAgain = () => act(async () => again.at(-1)?.());
  const said = () => {
    const last = seen.at(-1);
    return last?.status === "ready" ? last.problem : last?.status;
  };
  const launchers = () => {
    const last = seen.at(-1);
    return last?.status === "ready" ? last.launchers : [];
  };
  const stopped = () => fake.reads.map((read) => read?.signal?.aborted);
  return { fake, draw, readAgain, said, launchers, stopped };
}

describe("useLaunchers", () => {
  it("reads them only once wanted, and stops the read once not", async () => {
    const { draw, stopped } = reader(new Promise(() => undefined));
    const seen = [];
    for (const isWanted of [false, true, false]) {
      await draw(isWanted);
      seen.push(stopped());
    }
    expect(seen).toEqual([[], [false], [true]]);
  });

  it("keeps the newest read's answer, however late an older one's comes", async () => {
    const late = Promise.withResolvers<unknown>();
    const { fake, draw, said } = reader(late.promise, Promise.resolve(answer("second")));
    await draw(true);
    await act(async () => fake.up());
    const before = said();
    await act(async () => late.resolve(answer("first")));
    expect([before, said()]).toEqual(["second", "second"]);
  });

  it("reads them again when asked, what was read standing until then", async () => {
    const next = Promise.withResolvers<unknown>();
    const { draw, readAgain, said } = reader(Promise.resolve(answer("before")), next.promise);
    await draw(true);
    await readAgain();
    const between = said();
    await act(async () => next.resolve(answer("after")));
    expect([between, said()]).toEqual(["before", "after"]);
  });

  it("keeps the digest a launcher was first read with until asked to read it again", async () => {
    const { fake, draw, readAgain, launchers } = reader(
      running("wrapper", "1"),
      running("moved", "2"),
      running("moved", "2"),
    );
    const shown = () => launchers().map((l) => [l.command[0], l.digest?.[0]]);
    await draw(true);
    const seen = [shown()];
    await act(async () => fake.up());
    seen.push(shown());
    await readAgain();
    expect([...seen, shown()]).toEqual([[["wrapper", "1"]], [["moved", "1"]], [["moved", "2"]]]);
  });

  it("gives nothing read before an agent's start, once it has started again", async () => {
    const next = Promise.withResolvers<unknown>();
    const { draw, said } = reader(Promise.resolve(answer("before")), next.promise);
    await draw(true, 1);
    const seen = [said()];
    await draw(true, 2);
    seen.push(said());
    await act(async () => next.resolve(answer("after")));
    expect([...seen, said()]).toEqual(["before", "reading", "after"]);
  });
});
