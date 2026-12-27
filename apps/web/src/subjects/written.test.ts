import { describe, expect, it } from "vitest";
import type { Narrowed, Search } from "./search.ts";
import { fakeSubjects } from "./subjects.fixture.ts";
import { listing, on, type WrittenAt } from "./written.fixture.ts";
import { readWritten } from "./written.ts";

/** What is `written` as it is read, and what the daemon was asked. */
function daemon(written: readonly WrittenAt[], over: Partial<Search> = {}) {
  const fake = fakeSubjects(listing(written, over));
  const named: (string | null)[] = [];
  const read = (narrowed: Narrowed, after: string | null = null) =>
    readWritten(narrowed, (names) => named.push(...names))(
      fake.stores.client,
      after,
      new AbortController().signal,
    );
  const asked = () =>
    fake.sent.flatMap((sent) =>
      "path" in sent ? [Object.fromEntries(new URL(sent.path, "http://a").searchParams)] : [],
    );
  return { asked, named, read };
}

const TWELVE = Array.from({ length: 12 }, (_, i): WrittenAt => [i + 1, on(26, 11, 12 - i)]);

describe("readWritten", () => {
  it("reads each task once, by the last written, a page at a time", async () => {
    const { read, asked } = daemon([...TWELVE, [1, on(20)]]);
    const first = await read({});
    const second = await read({}, first.next);
    const numbers = [...first.rows, ...second.rows].map(({ result }) => result.task?.shortId);
    expect(numbers).toEqual(TWELVE.map(([n]) => `LK-${n}`));
    expect([first.count, second.next, asked().length]).toEqual([12, null, 2]);
  });

  it("asks for no more than the project, the kind and the time", async () => {
    const { read, asked } = daemon([]);
    const narrowed = { kind: "web", since: on(25), before: on(26) } as const;
    await read({ ...narrowed, project: null });
    expect(asked()).toEqual([{ ...narrowed, project: "", find: "" }]);
  });

  it("tells of every project that has something, asked for or not", async () => {
    const elsewhere = [null, "quince"].map((project) => ({ project, count: 1 }));
    const { read, named } = daemon([[1, on(26)]], { elsewhere });
    await read({ project: "larkspur" });
    expect(named).toEqual(["larkspur", null, "quince"]);
  });

  it("says when some may be missing, and fails where it had no time for any", async () => {
    const one: readonly WrittenAt[] = [[1, on(26)]];
    const cuts = await Promise.all(
      [{ outOfTime: true }, { more: true }, {}].map((over) => daemon(one, over).read({})),
    );
    expect(cuts.map(({ rows }) => rows.map(({ isCut }) => isCut))).toEqual([
      [true],
      [true],
      [false],
    ]);
    await expect(daemon([], { outOfTime: true }).read({})).rejects.toThrow("ran out of time");
  });
});
