// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useRemoteSessions, type Way } from "./elsewhere.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  vi.useRealTimers();
});

const NOTHING = { box: null, sessions: [], repositories: [] };
const WAY: Way = { name: "devbox", digest: "0a" };
const PATH = "/v1/launchers/devbox/sessions?";

const pass = (ms: number) => act(async () => vi.advanceTimersByTimeAsync(ms));

function probe(answer: () => unknown) {
  vi.useFakeTimers();
  const fake = fakeSubjects(answer);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: ReturnType<typeof useRemoteSessions>[] = [];
  const Probe = ({ way, search }: { way: Way | null; search: string }) => {
    seen.push(useRemoteSessions(way, search));
    return null;
  };
  const show = (way: Way | null, search = "") =>
    act(() =>
      root.render(createElement(fake.Provide, null, createElement(Probe, { way, search }))),
    );
  const asked = () => fake.sent.flatMap((s) => (s.type === "get" ? [s.path] : []));
  return { show, asked, reads: fake.reads, now: () => seen.at(-1) };
}

describe("useRemoteSessions", () => {
  it("asks nothing without a way there, as asking runs a command", async () => {
    const { show, asked, now } = probe(() => NOTHING);
    show(null);
    await pass(1000);
    expect([asked(), now()?.read.status]).toEqual([[], "reading"]);
  });

  it("asks for words once they have stood, and not for each letter", async () => {
    const { show, asked } = probe(() => NOTHING);
    for (const words of ["l", "lo", "log in"]) {
      show(WAY, words);
      await pass(200);
    }
    const before = asked().length;
    await pass(200);
    expect([before, asked()]).toEqual([0, [`${PATH}search=log+in&digest=0a`]]);
  });

  it("gives up an ask whose words changed, and shows no answer of it", async () => {
    const { show, reads, now } = probe(() => new Promise(() => undefined));
    show(WAY);
    await pass(0);
    show(WAY, "x");
    expect([reads.map((read) => read?.signal?.aborted), now()?.read.status]).toEqual([
      [true],
      "reading",
    ]);
  });

  it("asks again after a failure, only when it is told to", async () => {
    const answers = [() => Promise.reject(new Error("away")), () => NOTHING];
    const { show, asked, now } = probe(() => answers.shift()?.());
    show(WAY);
    await pass(1000);
    const failed = [asked().length, now()?.read.status];
    await act(async () => now()?.askAgain());
    expect([failed, asked().length, now()?.read.status]).toEqual([[1, "failed"], 2, "ready"]);
  });
});
