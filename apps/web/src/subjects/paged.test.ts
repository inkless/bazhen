// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { type Listed, type Page, type PagedLists, type ReadLists, usePagedLists } from "./paged.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

type Row = { readonly id: string };
type Kept = { current: ReadLists<string, Row> | null };

const idOf = ({ id }: Row) => id;
const NOWHERE: ReadonlyMap<string, string> = new Map();

/** A list of `ids` that gives two at a time, once `waits` is over, and fails while `fails` says why. */
function listOf(...ids: string[]) {
  const list = {
    ids,
    fails: null as string | null,
    waits: null as Promise<void> | null,
    asked: [] as (string | null)[],
  };
  const read = (_: unknown, after: string | null): Promise<Page<Row>> => {
    list.asked.push(after);
    if (list.fails !== null) return Promise.reject(new Error(list.fails));
    const from = after === null ? 0 : list.ids.indexOf(after) + 1;
    const rows = list.ids.slice(from, from + 2);
    const next = from + 2 < list.ids.length ? (rows.at(-1) ?? null) : null;
    const page = { rows: rows.map((id) => ({ id })), count: list.ids.length, next };
    return list.waits === null ? Promise.resolve(page) : list.waits.then(() => page);
  };
  return { list, listed: { read } satisfies Listed<Row> };
}

function screen(kept: Kept = { current: null }) {
  const fake = fakeSubjects();
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  let last: PagedLists<string, Row> | undefined;
  type Asked = {
    asked: string;
    lists: ReadonlyMap<string, Listed<Row>> | null;
    changed?: ReadonlyMap<string, string>;
  };
  const Probe = ({ asked, lists, changed = NOWHERE }: Asked) => {
    last = usePagedLists(asked, lists, idOf, changed, kept);
    return null;
  };
  const draw = (asked: Asked) =>
    act(async () => root.render(createElement(fake.Provide, null, createElement(Probe, asked))));
  const drawn = (list = "a") => last?.read?.lists.get(list)?.rows.map(idOf);
  return {
    fake,
    draw,
    drawn,
    read: () => last?.read,
    failed: () => last?.failed,
    more: (times = 1) =>
      act(async () => {
        for (let n = 0; n < times; n += 1) last?.readMore("a");
      }),
    again: () => act(async () => last?.readAgain()),
    leave: () => act(() => root.render(null)),
  };
}

describe("usePagedLists", () => {
  it("reads each list a page at a time to its end, and asks for none past it", async () => {
    const { list, listed } = listOf("1", "2", "3", "4", "5");
    const { draw, drawn, more } = screen();
    await draw({ asked: "k", lists: new Map([["a", listed]]) });
    const seen = [drawn()];
    for (let n = 0; n < 3; n += 1) {
      await more();
      seen.push(drawn());
    }
    expect([seen, list.asked]).toEqual([
      [
        ["1", "2"],
        ["1", "2", "3", "4"],
        ["1", "2", "3", "4", "5"],
        ["1", "2", "3", "4", "5"],
      ],
      [null, "2", "4"],
    ]);
  });

  it("asks for a page once, however often it is asked for as it is being read", async () => {
    const { list, listed } = listOf("1", "2", "3", "4", "5");
    const { draw, drawn, more } = screen();
    await draw({ asked: "k", lists: new Map([["a", listed]]) });
    await more(2);
    expect([drawn(), list.asked]).toEqual([
      ["1", "2", "3", "4"],
      [null, "2"],
    ]);
  });

  it("draws a row once that is on the next page too, having moved down since", async () => {
    const { list, listed } = listOf("1", "2", "3", "4", "5");
    const { draw, drawn, more } = screen();
    await draw({ asked: "k", lists: new Map([["a", listed]]) });
    list.ids = ["2", "1", "3", "4", "5"];
    await more();
    expect(drawn()).toEqual(["1", "2", "3"]);
  });

  it("puts what is new on top as the first page is read again, and keeps the rows under it", async () => {
    const { list, listed } = listOf("1", "2", "3", "4", "5");
    const { draw, drawn, more, fake } = screen();
    await draw({ asked: "k", lists: new Map([["a", listed]]) });
    await more();
    list.ids.unshift("0");
    await act(async () => fake.up());
    const renewed = drawn();
    await more();
    expect([renewed, drawn()]).toEqual([
      ["0", "1", "2", "3", "4"],
      ["0", "1", "2", "3", "4", "5"],
    ]);
  });

  it("begins anew where more came than a page holds, as what lies between isn't known", async () => {
    const { list, listed } = listOf("1", "2", "3", "4", "5");
    const { draw, drawn, more, fake } = screen();
    await draw({ asked: "k", lists: new Map([["a", listed]]) });
    await more();
    list.ids.unshift("-2", "-1", "0");
    await act(async () => fake.up());
    const renewed = drawn();
    await more();
    expect([renewed, drawn()]).toEqual([
      ["-2", "-1"],
      ["-2", "-1", "0", "1"],
    ]);
  });

  it("drops a page that lands once its list has begun anew", async () => {
    const { list, listed } = listOf("1", "2", "3", "4", "5");
    const { draw, drawn, more, fake } = screen();
    await draw({ asked: "k", lists: new Map([["a", listed]]) });
    const late = Promise.withResolvers<void>();
    list.waits = late.promise;
    await more();
    list.waits = null;
    list.ids.unshift("-2", "-1", "0");
    await act(async () => fake.up());
    await act(async () => late.resolve());
    await more();
    expect(drawn()).toEqual(["-2", "-1", "0", "1"]);
  });

  it("drops the rows known to be in another list now, once it has read again", async () => {
    const { list, listed } = listOf("1", "2", "3", "4", "5");
    const { draw, drawn, more } = screen();
    const lists = new Map([["a", listed]]);
    await draw({ asked: "k", lists });
    await more();
    list.ids = ["1", "2", "4", "5"];
    await draw({
      asked: "k",
      lists,
      changed: new Map([
        ["3", "b"],
        ["4", "a"],
      ]),
    });
    expect(drawn()).toEqual(["1", "2", "4"]);
  });

  it("has none left of a list once it is read again as empty", async () => {
    const { list, listed } = listOf("1");
    const { draw, drawn, again } = screen();
    await draw({ asked: "k", lists: new Map([["a", listed]]) });
    list.ids = [];
    await again();
    expect(drawn()).toEqual([]);
  });

  it("keeps only the first page of a cut list as it is read again", async () => {
    const { list, listed } = listOf("1", "2", "3");
    const { draw, drawn, again } = screen();
    await draw({ asked: "k", lists: new Map([["a", { ...listed, isCut: true }]]) });
    list.ids.unshift("0");
    await again();
    expect(drawn()).toEqual(["0", "1"]);
  });

  it("says why a page can't be read, keeps those it has, and reads it once asked again", async () => {
    const { list, listed } = listOf("1", "2", "3");
    const { draw, drawn, read, more } = screen();
    await draw({ asked: "k", lists: new Map([["a", listed]]) });
    list.fails = "no answer";
    await more();
    const failed = [drawn(), read()?.lists.get("a")?.more];
    list.fails = null;
    await more();
    expect([failed, drawn()]).toEqual([
      [["1", "2"], { why: "no answer" }],
      ["1", "2", "3"],
    ]);
  });

  it("shows what was read until what is asked for now is, all of its lists at once", async () => {
    const one = listOf("1");
    const two = listOf("2");
    const { draw, drawn, read } = screen();
    await draw({ asked: "one", lists: new Map([["a", one.listed]]) });
    const landing = Promise.withResolvers<Page<Row>>();
    const slow: Listed<Row> = { read: () => landing.promise };
    const lists = new Map([
      ["a", two.listed],
      ["b", slow],
    ]);
    await draw({ asked: "two", lists });
    const before = [read()?.key, drawn(), drawn("b")];
    await act(async () => landing.resolve({ rows: [{ id: "3" }], count: 1, next: null }));
    expect([before, [read()?.key, drawn(), drawn("b")]]).toEqual([
      ["one", ["1"], undefined],
      ["two", ["2"], ["3"]],
    ]);
  });

  it("shows nothing of what was asked before once what is asked now can't be read", async () => {
    const one = listOf("1");
    const two = listOf("2");
    two.list.fails = "no answer";
    const { draw, read, failed, drawn, again } = screen();
    await draw({ asked: "one", lists: new Map([["a", one.listed]]) });
    await draw({ asked: "two", lists: new Map([["a", two.listed]]) });
    const before = [read(), failed()];
    two.list.fails = null;
    await again();
    expect([before, failed(), drawn()]).toEqual([[null, "no answer"], null, ["2"]]);
  });

  it("shows at once what an earlier screen read of the same, and goes on from there", async () => {
    const { listed } = listOf("1", "2", "3", "4", "5");
    const kept: Kept = { current: null };
    const lists = new Map([["a", listed]]);
    const first = screen(kept);
    await first.draw({ asked: "k", lists });
    await first.more();
    first.leave();
    const second = screen(kept);
    await second.draw({ asked: "k", lists: null });
    const atOnce = second.drawn();
    await second.draw({ asked: "k", lists });
    await second.more();
    const other = screen(kept);
    await other.draw({ asked: "other", lists: null });
    expect([atOnce, second.drawn(), other.read()]).toEqual([
      ["1", "2", "3", "4"],
      ["1", "2", "3", "4", "5"],
      null,
    ]);
  });
});
