// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import type { ListedProject } from "../../subjects/projects.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { EditProject } from "./EditProject.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const ID = wireId("proj", 1);
const LARK: ListedProject = {
  id: ID,
  name: "lark",
  folder: "/home/ana/lark",
  prefix: "LK",
  worktrees: true,
};
const DONE = { projectId: ID, name: "lark", folder: "/home/ana/lark", eventIds: [1] };

interface Said {
  readonly code: string | null;
  readonly message: string;
  readonly fields?: readonly { field: string; message: string }[];
}
const refused = (problem: Said) =>
  Promise.reject(Object.assign(new Error(problem.message), { problem }));

const lost = () => refused({ code: null, message: "no answer" });

/** The window over `project`, its requests answered with `replies` in turn and then as done. */
function open(project: ListedProject = LARK, ...replies: (() => unknown)[]) {
  const ended: string[] = [];
  const fake = fakeSubjects(() => (replies.shift() ?? (() => DONE))());
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const window = createElement(EditProject, {
    project,
    home: "/home/ana",
    isOpen: true,
    onClose: () => void ended.push("closed"),
    onForgotten: () => void ended.push("forgotten"),
  });
  const page = createElement(fake.Provide, null, window);
  act(() => root.render(createElement(HostContext, { value: fakeHost().host }, page)));
  const asks = () => fake.sent.flatMap((s) => (s.type === "act" ? [s] : []));
  return { ended, asks, bodies: () => asks().map(({ path, body }) => [path, body]) };
}

const field = (label: string) =>
  [...document.querySelectorAll("label")]
    .find((one) => one.textContent.startsWith(label))
    ?.querySelector("input");
/** Types past React's own setter on the element, which would hide the change from it. */
const type = (label: string, text: string) =>
  act(() => {
    const input = field(label);
    Reflect.set(HTMLInputElement.prototype, "value", text, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });
const press = (words: string) =>
  act(async () => {
    [...document.querySelectorAll("button")].find((b) => b.textContent === words)?.click();
  });
const flip = () => act(() => document.querySelector<HTMLElement>("[role=switch]")?.click());
const alerts = () => [...document.querySelectorAll("[role=alert]")].map((p) => p.textContent);
const SET = `/v1/projects/${ID}/set`;

describe("EditProject", () => {
  it("opens on what the project has, its home folder as ~", () => {
    open();
    expect([
      document.querySelector("h2")?.textContent,
      field("Folder")?.value,
      field("Letters")?.value,
      document.querySelector<HTMLInputElement>("[role=switch]")?.checked,
    ]).toEqual(["Edit lark", "~/lark", "LK", true]);
  });

  it("sends only what was changed, in one request, and closes", async () => {
    const { ended, bodies } = open();
    type("Letters", "la");
    flip();
    await press("Save");
    expect([bodies(), ended]).toEqual([[[SET, { prefix: "LA", worktrees: false }]], ["closed"]]);
  });

  it("closes without a request where nothing was changed", async () => {
    const { ended, bodies } = open({ ...LARK, prefix: undefined });
    type("Folder", " ~/lark ");
    await press("Save");
    expect([bodies(), ended]).toEqual([[], ["closed"]]);
  });

  it("says what is wrong under each field, goes to the first, and stays open with what was typed", async () => {
    const fields = [
      { field: "prefix", message: "PG is already used by playground" },
      { field: "folder", message: "~/larc does not exist" },
    ];
    const { ended } = open(LARK, () =>
      refused({ code: "invalid_request", message: "both", fields }),
    );
    type("Folder", "~/larc");
    type("Letters", "PG");
    await press("Save");
    const seen = [alerts(), document.activeElement === field("Folder"), field("Folder")?.value];
    type("Folder", "~/lark");
    expect([seen, alerts(), ended]).toEqual([
      [["~/larc does not exist.", "PG is already used by playground."], true, "~/larc"],
      ["PG is already used by playground."],
      [],
    ]);
  });

  it("says letters that can't be used once they are left", async () => {
    open();
    type("Letters", "l");
    const typing = alerts();
    act(() => {
      field("Letters")?.focus();
      field("Letters")?.blur();
    });
    expect([typing, alerts()]).toEqual([[], ["Use 2 to 4 letters, A to Z."]]);
  });

  it("asks again under the same key after no answer, and sends what may stand though it is put back", async () => {
    const { asks } = open(LARK, lost, lost);
    type("Folder", "~/larch");
    await press("Save");
    const said = alerts();
    await press("Save");
    type("Folder", "~/lark");
    await press("Save");
    const [first, second, third] = asks();
    expect([said, first?.body, second, third?.body]).toEqual([
      ["no answer"],
      { folder: "~/larch" },
      first,
      { folder: "~/lark" },
    ]);
  });

  it("forgets the project only once that is confirmed", async () => {
    const { ended, bodies } = open();
    await press("Forget project…");
    const before = bodies();
    await press("Forget project");
    expect([before, bodies(), ended]).toEqual([
      [],
      [[`/v1/projects/${ID}/forget`, {}]],
      ["forgotten"],
    ]);
  });

  it("stays open and says why where the project couldn't be forgotten", async () => {
    const { ended } = open(LARK, () => refused({ code: "unavailable", message: "try later" }));
    await press("Forget project…");
    await press("Forget project");
    expect([alerts(), ended]).toEqual([["try later"], []]);
  });
});
