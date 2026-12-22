// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { ShellListRow } from "@bazhen/protocol/web";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { LiveGoTo } from "./LiveGoTo.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  window.history.replaceState(null, "", "/");
});

const nothing = () => undefined;

/** Go to over fake stores, closed until `open` says otherwise. */
function goTo() {
  const fake = fakeSubjects();
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const draw = (isOpen: boolean) => {
    const palette = createElement(LiveGoTo, { isOpen, onOpenChange: nothing, close: nothing });
    act(() => root.render(createElement(fake.Provide, null, palette)));
  };
  draw(false);
  return { fake, open: () => draw(true), close: () => draw(false) };
}

/** Types `text` into Go to's field, as a person does. */
function type(text: string) {
  const field = document.querySelector<HTMLInputElement>(".command-palette-input");
  act(() => {
    Reflect.set(HTMLInputElement.prototype, "value", text, field);
    field?.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

const rows = () => [...document.querySelectorAll<HTMLElement>("[role=menuitem]")];
const said = (row: HTMLElement, part: string) =>
  row.querySelector(`.command-palette-${part}`)?.textContent;
const listed = () => rows().map((row) => [said(row, "label"), said(row, "detail")]);
const pick = (label: string) =>
  act(() =>
    rows()
      .find((row) => said(row, "label") === label)
      ?.click(),
  );

/** The shells view's `n`th row, a standalone shell unless `over` says otherwise. */
const shell = (n: number, over: Partial<ShellListRow>): ShellListRow => ({
  id: wireId("term", n),
  environmentId: wireId("env", 1),
  state: "running",
  generation: 1,
  linkedAgentId: null,
  name: null,
  label: "larkspur",
  busy: false,
  cwd: "/srv/larkspur",
  currentCwd: null,
  needsRestart: false,
  openedAt: null,
  creatingSince: null,
  started: true,
  givenUp: false,
  retypeable: false,
  ...over,
});

const BODY = {
  fields: { shellCount: 2 },
  lists: {
    folders: [],
    shells: [
      shell(1, { label: "notes", cwd: "/srv/notes" }),
      shell(2, { label: "tests", linkedAgentId: wireId("agent", 1) }),
    ],
  },
};

describe("LiveGoTo", () => {
  it("reads nothing until it is first opened, then reads once however often it opens", () => {
    const { fake, open, close } = goTo();
    const before = fake.sent.length;
    open();
    close();
    open();
    expect([before, fake.sent]).toEqual([
      0,
      [expect.objectContaining({ type: "open", view: "shells", args: { shown: 100 } })],
    ]);
  });

  it("lists the shells the daemon shows, and follows a change", () => {
    const { fake, open } = goTo();
    open();
    act(() => fake.view(fake.opened(1).sub, BODY));
    type("$");
    const first = listed();
    const renamed = shell(1, { label: "journal", cwd: "/srv/notes" });
    act(() => fake.changes(1, [{ op: "put", list: "shells", row: renamed }]));
    expect([first, listed()[0]]).toEqual([
      [
        ["notes", "/srv/notes"],
        ["tests", "with an agent"],
      ],
      ["journal", "/srv/notes"],
    ]);
  });

  it.each([
    ["a standalone shell to its own page", "notes", `/shells/${wireId("term", 1)}`],
    ["an agent's shell to that agent", "tests", `/agents/${wireId("agent", 1)}`],
  ])("goes from %s", (_, label, path) => {
    const { fake, open } = goTo();
    open();
    act(() => fake.view(fake.opened(1).sub, BODY));
    type("$");
    pick(label);
    expect(window.location.pathname).toBe(path);
  });
});
