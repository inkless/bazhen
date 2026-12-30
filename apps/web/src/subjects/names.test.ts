// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type NamesSought, useNames } from "./names.ts";
import { answerOf, namedFolder } from "./search.fixture.ts";
import { searchPath } from "./search.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  vi.useRealTimers();
});

const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const of = (find: string): NamesSought => ({ find, of: "names" });
const pathOf = (find: string) => searchPath(of(find));

/** Draws the hook over a daemon where each word is a folder's name, but for "gone", which fails. */
function drawn() {
  const fake = fakeSubjects((path) => {
    const find = new URL(path, "http://a").searchParams.get("find") ?? "";
    return find === "gone"
      ? Promise.reject(new Error("no answer"))
      : answerOf([], { names: [namedFolder(find, "plans")] });
  });
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  let last: ReturnType<typeof useNames> | undefined;
  const Probe = ({ isWanted }: { isWanted: boolean }) => {
    last = useNames(isWanted);
    return null;
  };
  const draw = (isWanted: boolean) =>
    act(() => root.render(createElement(fake.Provide, null, createElement(Probe, { isWanted }))));
  draw(true);
  const found = () => last?.[0] && { ...last[0], names: last[0].names.map(({ name }) => name) };
  return {
    draw,
    found,
    ask: (sought: NamesSought | null) => act(() => last?.[1](sought)),
    asked: () => fake.sent.flatMap((sent) => ("path" in sent ? [sent.path] : [])),
    isGivenUp: () => fake.reads.map((read) => read?.signal?.aborted),
  };
}

describe("what is called so", () => {
  it("is asked for once typing rests, and holds until the next is there", async () => {
    const { ask, asked, found } = drawn();
    ask(of("ma"));
    await pass(50);
    ask(of("mail"));
    await pass(99);
    expect([asked(), found()]).toEqual([[], null]);
    await pass(1);
    const mail = { path: pathOf("mail"), names: ["mail"], hasFailed: false };
    expect([asked(), found()]).toEqual([[pathOf("mail")], mail]);
    ask(of("mailbox"));
    expect(found()).toEqual(mail);
    await pass(100);
    expect(found()?.names).toEqual(["mailbox"]);
  });

  it("is given up where more is typed, and where it is no longer wanted", async () => {
    const { ask, draw, found, isGivenUp } = drawn();
    ask(of("mail"));
    act(() => void vi.advanceTimersByTime(100));
    ask(of("mailbox"));
    act(() => void vi.advanceTimersByTime(100));
    draw(false);
    await pass(0);
    expect([isGivenUp(), found()]).toEqual([[true, true], null]);
  });

  it("is none where it can't be read, of that search, and nothing once nothing is asked for", async () => {
    const { ask, found } = drawn();
    ask(of("gone"));
    await pass(100);
    expect(found()).toEqual({ path: pathOf("gone"), names: [], hasFailed: true });
    ask(null);
    expect(found()).toBeNull();
  });
});
