// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { type Quoted, useComments } from "./comments.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const AT: Quoted = {
  repository: "/lark",
  path: "a.ts",
  first: { side: "additions", line: 1 },
  last: { side: "additions", line: 1 },
  quote: ["+a"],
  before: [],
  after: [],
  alike: { nth: 0, of: 1 },
};

it("shows an agent's comments as they are made, and no other's", () => {
  const { Provide } = fakeSubjects();
  const seen: Record<string, ReturnType<typeof useComments>> = {};
  const Reads = ({ id }: { id: string }) => {
    seen[id] = useComments(id);
    return null;
  };
  const root = createRoot(document.createElement("div"));
  act(() =>
    root.render(
      createElement(
        Provide,
        null,
        createElement(Reads, { id: "a" }),
        createElement(Reads, { id: "b" }),
      ),
    ),
  );
  act(() => seen["a"]?.act.open(AT));
  act(() => seen["a"]?.act.write("Why?"));
  const draft = seen["a"]?.draft;
  act(() => seen["a"]?.act.add());
  expect([draft?.text, seen["a"]?.comments, seen["b"]?.comments, seen["b"]?.draft]).toEqual([
    "Why?",
    [{ id: 1, at: AT, text: "Why?" }],
    [],
    null,
  ]);
  act(() => root.unmount());
});
