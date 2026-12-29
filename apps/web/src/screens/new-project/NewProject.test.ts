// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ProjectsProvider } from "../../shell/project.tsx";
import { projectsBody, type Listed, rowsBody } from "../../shell/projects.fixture.ts";
import type { Making } from "../../shell/Shell.tsx";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { NewProject } from "./NewProject.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"], shouldAdvanceTime: true });
});
afterEach(() => {
  unmount();
  vi.useRealTimers();
});

const MADE = {
  projectId: wireId("proj", 9),
  name: "Willow",
  folder: "/home/ana/willow",
  eventIds: [1],
};
const refused = (code: string | null, message: string) =>
  Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));
const suggests = (prefix: string) => () => ({ at: 1, body: { fields: { prefix }, lists: {} } });
const noLetters = () => refused("unavailable", "");

/** The form, open; each project asked for is answered by `reply`, and each read of letters by `letters`. */
function open(reply: () => unknown, letters: () => unknown = suggests("WL")) {
  const made: Parameters<Making["onMade"]>[0][] = [];
  const closed: boolean[] = [];
  const page = mount((path: string) => (path === "/v1/projects" ? reply() : letters()), null);
  const form = createElement(NewProject, {
    isOpen: true,
    onOpenChange: (isOpen) => void closed.push(isOpen),
    onMade: (project) => void made.push(project),
  });
  page.render(createElement(ProjectsProvider, null, form));
  const { fake } = page;
  const asks = () =>
    fake.sent.flatMap((s) => (s.type === "act" && s.path === "/v1/projects" ? [s] : []));
  const list = (...projects: readonly Listed[]) => {
    const asked = fake.sent.filter((s) => s.type === "open");
    for (const { sub, view } of asked) {
      act(() => fake.view(sub, view === "agents" ? projectsBody([]) : rowsBody(projects)));
    }
  };
  return { made, closed, asks, list };
}

const field = (label: string) =>
  [...document.querySelectorAll("label")]
    .find((one) => one.textContent?.startsWith(label))
    ?.querySelector("input");
const type = (label: string, text: string) =>
  act(() => {
    const input = field(label);
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(HTMLInputElement.prototype, "value", text, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });
const leave = (label: string) =>
  act(() => field(label)?.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
const button = (label: string) =>
  [...document.querySelectorAll("button")].find((one) => one.textContent?.startsWith(label));
const press = (label: string) =>
  act(async () => {
    button(label)?.click();
    await vi.advanceTimersByTimeAsync(0);
  });
/** Lets a name stand for as long as its letters wait. */
const settle = () => act(() => vi.advanceTimersByTimeAsync(300));
const alerts = () => [...document.querySelectorAll('[role="alert"]')].map((e) => e.textContent);
const hint = () => document.querySelector(".start-agent-hint")?.textContent;
const LABELS = ["Name", "Folder", "Letters"];
/** The fields marked wrong, and the one with focus. */
const marked = () => [
  LABELS.filter((label) => field(label)?.getAttribute("aria-invalid") === "true"),
  LABELS.find((label) => field(label) === document.activeElement),
];

async function fill(name: string, folder: string) {
  type("Name", name);
  type("Folder", folder);
  await settle();
}

describe("NewProject", () => {
  it("sends the name, the folder and the letters shown, and hands on the project made", async () => {
    const { made, asks } = open(() => MADE);
    await fill(" Willow ", " ~/willow ");
    const shown = [field("Letters")?.value, hint()];
    await press("Create project");
    expect([shown, asks().map((s) => s.body), made]).toEqual([
      ["WL", "Its tasks will be WL-1, WL-2 and so on."],
      [{ name: "Willow", folder: "~/willow", worktrees: true, prefix: "WL" }],
      [expect.objectContaining({ id: MADE.projectId, name: "Willow" })],
    ]);
  });

  it("waits for a name and a folder", async () => {
    open(() => MADE);
    const isOff = [button("Create project")?.disabled];
    await fill("Willow", " ");
    isOff.push(button("Create project")?.disabled);
    type("Folder", "~/willow");
    expect([...isOff, button("Create project")?.disabled]).toEqual([true, true, false]);
  });

  it("makes one without worktrees once its switch is off", async () => {
    const { asks } = open(() => MADE);
    await fill("Willow", "~/willow");
    act(() => document.querySelector<HTMLElement>("[role=switch]")?.click());
    await press("Create project");
    expect(asks().map((s) => s.body)).toEqual([
      { name: "Willow", folder: "~/willow", worktrees: false, prefix: "WL" },
    ]);
  });

  it("leaves the letters to the daemon where it hasn't suggested any for the name", async () => {
    const { asks } = open(() => MADE, noLetters);
    await fill("Willow", "~/willow");
    await press("Create project");
    expect(asks().map((s) => s.body)).toEqual([
      { name: "Willow", folder: "~/willow", worktrees: true },
    ]);
  });

  it("keeps letters typed, in capitals, as the name changes, until they are emptied", async () => {
    open(() => MADE);
    await fill("Willow", "~/willow");
    type("Letters", "wi");
    type("Name", "Willows");
    await settle();
    const kept = field("Letters")?.value;
    type("Letters", "");
    void leave("Letters");
    expect([kept, field("Letters")?.value]).toEqual(["WI", "WL"]);
  });

  it("says a mistake once its field is left, not while it is typed", async () => {
    const { list } = open(() => MADE);
    list([1, "Lark"]);
    type("Name", "lark");
    type("Letters", "w1");
    const typing = alerts();
    void leave("Name");
    void leave("Letters");
    expect([typing, alerts()]).toEqual([
      [],
      ["Lark is already in the list.", "Use 2 to 4 letters, A to Z."],
    ]);
  });

  it("sends nothing with a mistake in a field, and goes to the first", async () => {
    const { list, asks } = open(() => MADE);
    list([1, "Lark"]);
    await fill("lark", "~/lark");
    type("Letters", "w");
    await press("Create project");
    const first = marked();
    type("Name", "wren");
    await press("Create project");
    expect([first, marked(), asks()]).toEqual([
      [["Name", "Letters"], "Name"],
      [["Letters"], "Letters"],
      [],
    ]);
  });

  it("says a folder refused at its field, and keeps what was typed", async () => {
    const { made } = open(() => refused("invalid_request", "/willow does not exist"));
    await fill("Willow", "/willow");
    await press("Create project");
    expect([alerts(), marked(), LABELS.map((label) => field(label)?.value), made]).toEqual([
      ["/willow does not exist"],
      [["Folder"], "Folder"],
      ["Willow", "/willow", "WL"],
      [],
    ]);
  });

  it("says letters taken at theirs, and a name taken at its own once the list has it", async () => {
    const { list } = open(() => refused("conflict", "taken"));
    await fill("Willow", "~/willow");
    await press("Create project");
    const letters = [...marked(), hint()];
    list([1, "willow"]);
    expect([letters, marked(), alerts()]).toEqual([
      [["Letters"], "Letters", undefined],
      [["Name"], "Name"],
      ["taken"],
    ]);
  });

  it("asks again under the same key after no answer, though the list has the name by then", async () => {
    const replies = [() => refused(null, "no answer"), () => MADE];
    const { made, list, asks } = open(() => replies.shift()?.());
    await fill("Willow", "~/willow");
    await press("Create project");
    const said = alerts();
    list([9, "Willow"]);
    await press("Create project");
    const [first, again] = asks();
    expect([said, again, made.length]).toEqual([["no answer"], first, 1]);
  });

  it("asks again under the same key though its letters were suggested since", async () => {
    const replies = [() => refused(null, "no answer"), () => MADE];
    const { asks } = open(() => replies.shift()?.());
    type("Name", "Willow");
    type("Folder", "~/willow");
    await press("Create project");
    await settle();
    const shown = field("Letters")?.value;
    await press("Create project");
    const [first, again] = asks();
    expect([shown, first?.body, again]).toEqual([
      "WL",
      { name: "Willow", folder: "~/willow", worktrees: true },
      first,
    ]);
  });

  it("suggests other letters once those it suggested were taken", async () => {
    let free = "WL";
    const taken = () => {
      free = "WI";
      return refused("conflict", "taken");
    };
    const replies = [taken, () => MADE];
    const { asks } = open(
      () => replies.shift()?.(),
      () => suggests(free)(),
    );
    await fill("Willow", "~/willow");
    await press("Create project");
    await settle();
    const seen = [field("Letters")?.value, alerts()];
    await press("Create project");
    expect([...seen, asks().map((s) => s.body)]).toEqual([
      "WI",
      ["taken"],
      ["WL", "WI"].map((prefix) => ({
        name: "Willow",
        folder: "~/willow",
        worktrees: true,
        prefix,
      })),
    ]);
  });

  it("sends the letters suggested where those typed were emptied and not left", async () => {
    const { asks } = open(() => MADE);
    await fill("Willow", "~/willow");
    type("Letters", "wi");
    type("Letters", "");
    await press("Create project");
    expect(asks().map((s) => s.body)).toEqual([
      { name: "Willow", folder: "~/willow", worktrees: true, prefix: "WL" },
    ]);
  });

  it("keeps a line for a mistake in the name, and says one in the letters in their hint's place", async () => {
    open(() => MADE);
    const line = document.querySelector(".start-agent-line");
    const before = [line?.textContent, hint()];
    type("Name", "x".repeat(61));
    void leave("Name");
    type("Letters", "1");
    void leave("Letters");
    await settle();
    expect([before, [line?.textContent, hint()], alerts()[1]]).toEqual([
      ["", "Bazhen suggests them from the name."],
      [
        "A project's name is 1 to 60 characters, none of them invisible, and isn't an id.",
        undefined,
      ],
      "Use 2 to 4 letters, A to Z.",
    ]);
  });

  it("asks for the folders used last before it opens", () => {
    const { fake, render } = mount(() => undefined, null);
    render(
      createElement(
        ProjectsProvider,
        null,
        createElement(NewProject, {
          isOpen: false,
          onOpenChange: () => undefined,
          onMade: () => undefined,
        }),
      ),
    );
    expect(fake.sent).toContainEqual(
      expect.objectContaining({ type: "open", view: "recent_folders" }),
    );
  });

  it("can't be left while it waits", async () => {
    const { closed } = open(() => new Promise(() => undefined));
    await fill("Willow", "~/willow");
    await press("Create project");
    await press("Cancel");
    act(() => {
      const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true });
      document.activeElement?.dispatchEvent(escape);
    });
    expect([button("Cancel")?.disabled, closed]).toEqual([true, []]);
  });
});
