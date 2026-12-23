// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { type ReactNode, act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "./async.ts";
import {
  StoresContext,
  useKeptView,
  useView,
  useViewBody,
  useViewField,
  useViewOrder,
} from "./hooks.ts";
import { type Serve, fakeStores } from "./stores.fixture.ts";
import { viewRef } from "./views.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** Renders under stores fed by a fake client, in a page of its own. */
function mount(serve?: Serve) {
  const fake = fakeStores(undefined, serve);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const render = (node: ReactNode) =>
    act(() => root.render(createElement(StoresContext, { value: fake.stores }, node)));
  return { fake, render };
}

const REF = viewRef("needs_you", {});
const BODY: ViewBody = {
  fields: { closedCount: 1, title: "Needs you" },
  lists: { open: [{ id: "a" }, { id: "b" }] },
};

function Count({ seen }: { seen: unknown[] }) {
  seen.push(useViewField(REF, "closedCount"));
  return null;
}

function Order({ seen }: { seen: unknown[] }) {
  seen.push(useViewOrder(REF, "open"));
  return null;
}

function Status({ seen }: { seen: string[] }) {
  seen.push(useViewBody(viewRef("fleet", {})).status);
  return null;
}

/** Serves needs_you its body; any other view is gone. */
const serveNeedsYouAlone: Serve = (request) =>
  request.view === "needs_you" ? { body: BODY } : { gone: "unknown_view" };

let selected = 0;
function countLists(body: ViewBody): number {
  selected++;
  return Object.keys(body.lists).length;
}

function Inline({ seen, tick }: { seen: string[]; tick: number }) {
  seen.push(useViewBody(viewRef("needs_you", {})).status);
  return tick;
}

function Lists({ seen, tick }: { seen: Async<number>[]; tick: number }) {
  seen.push(useView(REF, countLists));
  return tick;
}

function Kept({ seen }: { seen: string[] }) {
  useKeptView(REF);
  seen.push(useViewBody(REF).status);
  return null;
}

describe("the store's hooks", () => {
  it("hear what a fake client serves each view it opens, after the open", async () => {
    const { render } = mount(serveNeedsYouAlone);
    const counts: unknown[] = [];
    const statuses: string[] = [];
    await act(async () =>
      render([
        createElement(Count, { key: "count", seen: counts }),
        createElement(Status, { key: "status", seen: statuses }),
      ]),
    );
    expect([counts, statuses]).toEqual([
      [undefined, 1],
      ["loading", "error"],
    ]);
  });

  it("read a field, and render again when a change sets it", () => {
    const { fake, render } = mount();
    const seen: unknown[] = [];
    render(createElement(Count, { seen }));
    act(() => fake.view(1, BODY));
    act(() => fake.changes(1, [{ op: "set", field: "title", value: "Inbox" }]));
    act(() => fake.changes(1, [{ op: "set", field: "closedCount", value: 2 }]));
    expect(seen).toEqual([undefined, 1, 2]);
  });

  it("read a list's order, and render again when a change orders it", () => {
    const { fake, render } = mount();
    const seen: unknown[] = [];
    render(createElement(Order, { seen }));
    act(() => fake.view(1, BODY));
    act(() => fake.changes(1, [{ op: "put", list: "open", row: { id: "a", seen: true } }]));
    act(() => fake.changes(1, [{ op: "order", list: "open", ids: ["b", "a"] }]));
    expect(seen).toEqual([undefined, ["a", "b"], ["b", "a"]]);
  });

  it("select a body once, keeping the selection while the body is the same", () => {
    const { fake, render } = mount();
    const seen: Async<number>[] = [];
    selected = 0;
    render(createElement(Lists, { seen, tick: 0 }));
    act(() => fake.view(1, BODY));
    render(createElement(Lists, { seen, tick: 1 }));
    expect([selected, seen.at(-1), seen.at(-1) === seen.at(-2)]).toEqual([
      1,
      { status: "ready", data: 1, stale: false },
      true,
    ]);
  });

  it("keep one view open for a ref built afresh each render", () => {
    const { fake, render } = mount();
    const seen: string[] = [];
    render(createElement(Inline, { seen, tick: 0 }));
    act(() => fake.view(1, BODY));
    render(createElement(Inline, { seen, tick: 1 }));
    render(createElement(Inline, { seen, tick: 2 }));
    expect([fake.sent.map((s) => s.type), seen.slice(-2)]).toEqual([["open"], ["ready", "ready"]]);
  });

  it("keep a view for a reader drawn in another's place", async () => {
    const { fake, render } = mount();
    const seen: string[] = [];
    render(createElement(Kept, { key: "first", seen: [] }));
    act(() => fake.view(1, BODY));
    await act(async () => render(createElement(Kept, { key: "second", seen })));
    expect([seen, fake.sent.map((s) => s.type)]).toEqual([["ready"], ["open"]]);
  });

  it("close a kept view once the task its last reader left in ends", async () => {
    const { fake, render } = mount();
    render(createElement(Kept, { seen: [] }));
    act(() => fake.view(1, BODY));
    const sent = () => fake.sent.map((s) => s.type);
    render(null);
    const before = sent();
    await Promise.resolve();
    expect([before, sent()]).toEqual([["open"], ["open", "close"]]);
  });

  it("throw when used outside a StoresContext", () => {
    const root = createRoot(document.createElement("div"));
    expect(() => act(() => root.render(createElement(Count, { seen: [] })))).toThrow(
      "a subject was used outside a StoresContext",
    );
  });
});
