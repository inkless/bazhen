import { describe, expect, it } from "vitest";
import { ViewOp, ViewResponse, ViewServerFrame } from "./gen/protocol.ts";
import {
  ViewApplyError,
  ViewBodyError,
  applyView,
  readViewBody,
  viewApplyCases,
  viewReadCases,
  type ViewApplyCase,
} from "./views.ts";

const { named, drawn } = viewApplyCases();
const { bodies, ops } = viewReadCases();
const taken = named.filter((c) => c.error === undefined);
const refused = named.filter((c) => c.error !== undefined);

/** What the case comes to: the body after it, or the rule it breaks; never a throw. */
const outcome = (c: ViewApplyCase) => {
  try {
    return [c.name, applyView(c.before, c.ops)];
  } catch (error) {
    return [c.name, error instanceof ViewApplyError ? error.rule : String(error)];
  }
};

const wanted = (c: ViewApplyCase) => [c.name, c.after ?? c.error];

const ruleOf = (text: string) => {
  try {
    readViewBody(JSON.parse(text));
    return null;
  } catch (error) {
    return error instanceof ViewBodyError ? error.rule : String(error);
  }
};

/** Whether a `changes` frame carrying `op`, as its text, is read. */
const frame = (op: string) =>
  ViewServerFrame.safeParse(JSON.parse(`{"type":"changes","sub":1,"gen":1,"at":2,"ops":[${op}]}`))
    .success;

describe("applyView", () => {
  it("turns each named body into the one after it", () => {
    expect(taken.map(outcome)).toEqual(taken.map(wanted));
  });

  it("refuses each named case by the rule the daemon's applier names", () => {
    expect(refused.map(outcome)).toEqual(refused.map(wanted));
  });

  it("turns each drawn body into the one after it, with the ops the daemon's diff made", () => {
    expect(drawn.map(outcome)).toEqual(drawn.map(wanted));
  });

  it("leaves the body it was given as it was", () => {
    const before = { fields: { n: 1 }, lists: { open: [{ id: "a" }, { id: "b" }] } };
    const held = structuredClone(before);
    applyView(before, [
      { op: "set", field: "n", value: 2 },
      { op: "drop", list: "open", id: "a" },
      { op: "put", list: "open", row: { id: "c" } },
      { op: "order", list: "open", ids: ["c", "b"] },
    ]);
    expect(before).toEqual(held);
  });
});

describe("readViewBody", () => {
  it("reads each body's text, or refuses it by the rule the daemon's reader names", () => {
    expect(bodies.map((b) => [b.name, ruleOf(b.text)])).toEqual(
      bodies.map((b) => [b.name, b.rule]),
    );
  });

  it("reads each op's text, or refuses it, as the daemon's reader does", () => {
    expect(ops.map((o) => [o.name, ViewOp.safeParse(JSON.parse(o.text)).success])).toEqual(
      ops.map((o) => [o.name, o.read]),
    );
  });

  it("refuses a view frame or a response whose body repeats an id or has a row with no string id", () => {
    const lists = [
      `{"open":[{"id":"a"},{"id":"b"}],"closed":[{"id":"a"}]}`,
      `{"open":[{"id":"a"},{"id":"a","v":1}]}`,
      `{"open":[{"id":"a"},{"v":2}]}`,
      `{"open":[{"id":7}]}`,
    ];
    expect(
      lists.map((list) => [
        ViewServerFrame.safeParse(
          JSON.parse(`{"type":"view","sub":1,"gen":1,"at":2,"body":{"fields":{},"lists":${list}}}`),
        ).success,
        ViewResponse.safeParse(JSON.parse(`{"at":2,"body":{"fields":{},"lists":${list}}}`)).success,
      ]),
    ).toEqual([
      [true, true],
      [false, false],
      [false, false],
      [false, false],
    ]);
  });

  it("refuses a changes frame that names a field or a list __proto__, before any op applies", () => {
    expect([
      frame(`{"op":"set","field":"n","value":1}`),
      frame(`{"op":"set","field":"__proto__","value":{"polluted":true}}`),
      frame(`{"op":"put","list":"__proto__","row":{"id":"a"}}`),
      frame(`{"op":"put","list":"open","row":{"id":"a","__proto__":{}}}`),
    ]).toEqual([true, false, false, false]);
  });
});
