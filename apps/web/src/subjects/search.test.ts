// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { answerOf, foundTask, namedFile, namedTask } from "./search.fixture.ts";
import {
  countOf,
  type HeldSearch,
  type Search,
  type Sought,
  searchPath,
  useFewer,
  useSearch,
  useWider,
  withoutOne,
} from "./search.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  vi.useRealTimers();
});

const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const named = (title: string, n = 1, over: Partial<Search> = {}) =>
  answerOf([foundTask(n, title)], over);
const NO_ANSWER = new Error("no answer");

/** Answers with each of `replies` in turn, those that are errors as failures. */
const inTurn =
  (...replies: (Search | Error)[]) =>
  () => {
    const next = replies.shift();
    return next instanceof Error ? Promise.reject(next) : next;
  };

/** Answers what `found` has for the words asked for, or `other`. */
const byWords =
  (found: Readonly<Record<string, Search | Error>>, other: Search) =>
  (path: string): unknown => {
    const answer = found[query(path)["find"] ?? ""] ?? other;
    return answer instanceof Error ? Promise.reject(answer) : answer;
  };

const titles = (held: HeldSearch | null | undefined) =>
  held?.found.results.map(({ task }) => task?.title);

const namesIn = (held: HeldSearch | null | undefined) => held?.found.names.map(({ name }) => name);

/** Draws a hook over a daemon that answers as `reply` does, with what is held kept above it. */
function drawn<T>(
  use: (sought: Sought | null, kept: Parameters<typeof useSearch>[1]) => T,
  reply: (path: string) => unknown,
) {
  const fake = fakeSubjects(reply);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  let last: T | undefined;
  const Page = ({ sought, kept }: { sought: Sought | null; kept: Parameters<typeof use>[1] }) => {
    last = use(sought, kept);
    return null;
  };
  const Above = ({ sought, isShown }: { sought: Sought | null; isShown: boolean }) => {
    const kept = useState<HeldSearch | null>(null);
    return isShown ? createElement(Page, { sought, kept }) : null;
  };
  const draw = (sought: Sought | null, isShown = true) =>
    act(async () =>
      root.render(createElement(fake.Provide, null, createElement(Above, { sought, isShown }))),
    );
  return {
    draw,
    reads: fake.reads,
    asked: () => fake.sent.flatMap((sent) => ("path" in sent ? [sent.path] : [])),
    last: () => last!,
  };
}

const query = (path: string) => Object.fromEntries(new URL(path, "http://a").searchParams);

describe("searchPath", () => {
  it("asks for the words in one project, in none, or in all", () => {
    const paths = [
      { find: " a b ", project: "x&y" },
      { find: "a", project: null },
      { find: "a" },
    ].map((sought) => query(searchPath(sought)));
    expect(paths).toEqual([
      { find: "a b", project: "x&y" },
      { find: "a", project: "" },
      { find: "a" },
    ]);
  });

  it("asks for no more than the daemon takes", () => {
    expect(query(searchPath({ find: "a".repeat(300) }, "next"))).toEqual({
      find: "a".repeat(200),
      after: "next",
    });
  });
});

describe("useSearch", () => {
  it("asks once typing rests, and gives up what is no longer wanted", async () => {
    const { draw, asked, reads, last } = drawn(useSearch, (path) => named(query(path)["find"]!));
    await draw({ find: "re" });
    await pass(100);
    await draw({ find: "rel" });
    await pass(150);
    expect([asked(), last().isSearching]).toEqual([[], true]);
    await pass(50);
    expect(asked().map((path) => query(path)["find"])).toEqual(["rel"]);
    expect([titles(last().held), last().isSearching]).toEqual([["rel"], false]);
    await draw({ find: "relo" });
    await act(() => vi.advanceTimersByTime(200));
    await draw(null);
    expect(reads.map((read) => read?.signal?.aborted)).toEqual([true, true]);
  });

  it("keeps what was found while the next is searched for", async () => {
    const { draw, last } = drawn(useSearch, (path) => named(query(path)["find"]!));
    await draw({ find: "one" });
    await pass(200);
    await draw({ find: "two" });
    expect([titles(last().held), last().held?.sought.find, last().isSearching]).toEqual([
      ["one"],
      "one",
      true,
    ]);
    await pass(200);
    expect([titles(last().held), last().isSearching]).toEqual([["two"], false]);
  });

  it("says why it failed, lets go of what other words found, and searches again when asked", async () => {
    const { draw, last } = drawn(useSearch, inTurn(named("one"), NO_ANSWER, named("two")));
    await draw({ find: "one" });
    await pass(200);
    await draw({ find: "two" });
    await pass(200);
    const { failure, held, isSearching } = last();
    expect([failure, held, isSearching]).toEqual(["no answer", null, false]);
    act(() => last().again());
    expect([last().failure, last().isSearching]).toEqual([null, true]);
    await pass(200);
    expect([last().failure, titles(last().held)]).toEqual([null, ["two"]]);
  });

  it("keeps what the same words found where they can't be searched for again", async () => {
    const { draw, last } = drawn(useSearch, inTurn(named("one"), NO_ANSWER));
    await draw({ find: "one" });
    await pass(200);
    act(() => last().again());
    await pass(200);
    expect([last().failure, titles(last().held)]).toEqual(["no answer", ["one"]]);
  });

  it("puts the next page behind the first, what moved between them once", async () => {
    const pages = [
      answerOf([foundTask(1, "a"), foundTask(2, "b")], {
        next: "n2",
        names: [namedTask(9, "x")],
        namesNext: "m",
      }),
      answerOf([foundTask(2, "b"), foundTask(3, "c")], { leftOut: 4 }),
    ];
    const { draw, last, asked } = drawn(useSearch, () => pages.shift());
    await draw({ find: "x", project: "p" });
    await pass(200);
    act(() => last().readMore?.());
    expect(last().readMore).toBeUndefined();
    await pass(0);
    expect(titles(last().held)).toEqual(["a", "b", "c"]);
    expect([last().held?.found.leftOut, last().readMore]).toEqual([4, undefined]);
    const { names, nameCount, namesNext } = last().held!.found;
    expect([names.length, nameCount, namesNext]).toEqual([1, 1, "m"]);
    expect(query(asked()[1]!)).toEqual({ find: "x", project: "p", after: "n2" });
  });

  it("can read the next page again after it failed", async () => {
    const replies = inTurn(named("a", 1, { next: "n" }), NO_ANSWER, named("b", 2));
    const { draw, last } = drawn(useSearch, replies);
    await draw({ find: "x" });
    await pass(200);
    act(() => last().readMore?.());
    await pass(0);
    expect([last().failure, titles(last().held)]).toEqual(["no answer", ["a"]]);
    act(() => last().readMore?.());
    await pass(0);
    expect([last().failure, titles(last().held)]).toEqual([null, ["a", "b"]]);
  });

  it("shows a page that comes back what it had, and asks anew only once that is old", async () => {
    const { draw, last, asked } = drawn(useSearch, () => named("a"));
    await draw({ find: "x" });
    await pass(200);
    await draw({ find: "x" }, false);
    await pass(30_000);
    await draw({ find: "x" });
    await pass(200);
    expect([asked().length, titles(last().held)]).toEqual([1, ["a"]]);
    await draw({ find: "x" }, false);
    await pass(60_000);
    await draw({ find: "x" });
    expect(titles(last().held)).toEqual(["a"]);
    await pass(200);
    expect(asked().length).toBe(2);
  });
});

describe("what a person did to what was found", () => {
  it("keeps every name open for the same words, though they are searched for again", async () => {
    const { draw, last } = drawn(useSearch, () => named("a"));
    await draw({ find: "x" });
    await pass(200);
    act(() => last().moreNames?.());
    await draw({ find: "x" }, false);
    await pass(60_000);
    await draw({ find: "x", project: "p" });
    await pass(200);
    expect([last().held?.sought.project, last().held?.isAllNames]).toEqual(["p", true]);
    await draw({ find: "y" });
    await pass(200);
    expect(last().held?.isAllNames).toBe(false);
  });

  it("keeps every page read, however old, for a page the person comes back to", async () => {
    const replies = inTurn(named("a", 1, { next: "n" }), named("b", 2));
    const { draw, last, asked } = drawn(useSearch, replies);
    await draw({ find: "x" });
    await pass(200);
    act(() => last().readMore?.());
    await pass(0);
    await draw({ find: "x" }, false);
    await pass(60_000);
    await draw({ find: "x" });
    await pass(200);
    expect([asked().length, titles(last().held)]).toEqual([2, ["a", "b"]]);
  });
});

describe("the names found", () => {
  it("opens every name read, then reads those after, and keeps the text", async () => {
    const replies = inTurn(
      answerOf([foundTask(1, "a")], { names: [namedTask(2, "b")], nameCount: 2, namesNext: "m" }),
      answerOf([], { names: [namedTask(2, "b"), namedTask(3, "c")], nameCount: 2 }),
    );
    const { draw, last, asked } = drawn(useSearch, replies);
    await draw({ find: "x" });
    await pass(200);
    act(() => last().moreNames?.());
    expect([last().held?.isAllNames, asked().length]).toEqual([true, 1]);
    act(() => last().moreNames?.());
    expect([last().moreNames, last().readMore]).toEqual([undefined, undefined]);
    await pass(0);
    expect([namesIn(last().held), titles(last().held)]).toEqual([["b", "c"], ["a"]]);
    expect([last().held?.found.namesNext, query(asked()[1]!)]).toEqual([
      null,
      { find: "x", after: "m" },
    ]);
  });

  it("reads those that are called just so, a page at a time, whatever the name", async () => {
    const one = namedFile("constructor", [1, "a"]);
    const two = namedFile("constructor", [2, "b"]);
    const replies = inTurn(
      answerOf([], { names: [{ ...one, alike: 9 }] }),
      answerOf([], { names: [one], namesNext: "m" }),
      answerOf([], { names: [two] }),
    );
    const { draw, last, asked } = drawn(useSearch, replies);
    await draw({ find: "x", project: "p" });
    await pass(200);
    expect(last().held?.called.get("constructor")).toBeUndefined();
    act(() => last().moreCalled?.("constructor"));
    await pass(0);
    act(() => last().moreCalled?.("constructor"));
    await pass(0);
    expect(last().held?.called.get("constructor")).toEqual({ names: [one, two], next: null });
    const own = { find: "x", project: "p", called: "constructor" };
    expect(asked().slice(1).map(query)).toEqual([own, { ...own, after: "m" }]);
  });

  it("gives up what it reads for words no longer sought", async () => {
    const { draw, last, reads } = drawn(useSearch, () => named("a", 1, { next: "n" }));
    await draw({ find: "x" });
    await pass(200);
    await act(() => {
      last().readMore?.();
      return Promise.resolve();
    });
    await draw({ find: "y" });
    await pass(200);
    expect([titles(last().held), last().readMore]).toEqual([["a"], expect.any(Function)]);
    expect(reads.length).toBe(3);
  });

  it("counts none that are only like what was typed", () => {
    const like = answerOf([], { names: [namedTask(1, "mermaid", { like: "mermaid" })] });
    expect([countOf(like), countOf(named("a", 1, { nameCount: 2 }))]).toEqual([0, 3]);
  });
});

describe("withoutOne", () => {
  it("leaves out each of the three longest words in turn", () => {
    expect(
      withoutOne({ find: "a window Window sized to it" }).map(({ word, sought }) => [
        word,
        sought.find,
      ]),
    ).toEqual([
      ["Window", "a sized to it"],
      ["sized", "a Window to it"],
      ["to", "a Window sized it"],
    ]);
    expect(withoutOne({ find: " one " })).toEqual([]);
    expect(withoutOne({ find: '"one two" 5"' }).map(({ sought }) => sought.find)).toEqual([
      '5"',
      '"one two"',
    ]);
  });
});

const fewer = (reply: (path: string) => unknown) => drawn((sought) => useFewer(sought), reply);

describe("useFewer", () => {
  it("finds what has one word fewer, the fewest first, and not what has none", async () => {
    const many = answerOf([1, 2].map((n) => foundTask(n, "many")));
    const found = { "size it": many, "wiindow it": answerOf([]) };
    const { draw, last, asked } = fewer(byWords(found, named("few")));
    await draw({ find: "wiindow size it", project: "p" });
    await pass(0);
    expect(last()?.map(({ word, found: { results } }) => [word, results.length])).toEqual([
      ["it", 1],
      ["wiindow", 2],
    ]);
    expect(asked().every((path) => query(path)["project"] === "p")).toBe(true);
  });

  it("looks in every project where its own has none of it either", async () => {
    const answers = [answerOf([]), answerOf([]), named("a"), named("b")];
    const { draw, last, asked } = fewer(inTurn(...answers));
    await draw({ find: "one two", project: "p" });
    expect(last()?.map(({ sought }) => sought.project)).toEqual([undefined, undefined]);
    expect(asked().map((path) => query(path)["project"])).toEqual(["p", "p", undefined, undefined]);
  });

  it("has nothing for what is no longer sought, and none where it can't be read", async () => {
    const { draw, last } = fewer(byWords({ b: NO_ANSWER }, named("a")));
    await draw({ find: "one two" });
    expect(last()?.length).toBe(2);
    await draw(null);
    expect(last()).toBeNull();
    await draw({ find: "a b" });
    await pass(0);
    expect(last()).toEqual([]);
  });
});

describe("useWider", () => {
  it("counts what the words find of any kind and time, where some were left out", async () => {
    const { draw, last, asked } = drawn(
      (sought) => useWider(sought),
      () => named("a"),
    );
    await draw({ find: "one", project: "p" });
    expect([last(), asked()]).toEqual([null, []]);
    await draw({ find: "one", project: "p", kind: "picture", before: "2026-12-26" });
    await pass(0);
    expect(last()).toBe(1);
    expect(asked().map(query)).toEqual([{ find: "one", project: "p" }]);
  });

  it("counts tasks alone where they alone are sought, in any state", async () => {
    const { draw, last, asked } = drawn(
      (sought) => useWider(sought),
      () => named("a"),
    );
    await draw({ find: "one", of: "tasks" });
    expect(asked()).toEqual([]);
    await draw({ find: "one", of: "tasks", state: "held" });
    await pass(0);
    expect([last(), asked().map(query)]).toEqual([1, [{ find: "one", of: "tasks" }]]);
  });

  it("offers nothing it can't read, nor what was counted for other words", async () => {
    const { draw, last } = drawn(
      (sought) => useWider(sought),
      byWords({ two: NO_ANSWER }, named("a")),
    );
    await draw({ find: "one", kind: "web" });
    await pass(0);
    expect(last()).toBe(1);
    await draw({ find: "two", kind: "web" });
    await pass(0);
    expect(last()).toBeNull();
  });
});
