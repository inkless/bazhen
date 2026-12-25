// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ProjectsProvider } from "../../shell/project.tsx";
import { type Groups, projectsBody, type Saved, savedBody } from "../../shell/projects.fixture.ts";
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

/** The form, open; each save is answered by `reply`, and each read of letters by `letters`. */
function open(
  reply: () => unknown,
  letters: () => unknown = suggests("WL"),
  start?: Making["start"],
) {
  const made: Parameters<Making["onMade"]>[0][] = [];
  const closed: boolean[] = [];
  const page = mount((path: string) => (path === "/v1/projects" ? reply() : letters()), null);
  const form = createElement(NewProject, {
    isOpen: true,
    start,
    onOpenChange: (isOpen) => void closed.push(isOpen),
    onMade: (project) => void made.push(project),
  });
  page.render(createElement(ProjectsProvider, null, form));
  const { fake } = page;
  const saves = () =>
    fake.sent.flatMap((s) => (s.type === "act" && s.path === "/v1/projects" ? [s] : []));
  const show = (groups: Groups, ...projects: readonly Saved[]) => {
    const asked = fake.sent.filter((s) => s.type === "open");
    for (const { sub, view } of asked) {
      act(() => fake.view(sub, view === "agents" ? projectsBody(groups) : savedBody(projects)));
    }
  };
  const list = (...projects: readonly Saved[]) => show([], ...projects);
  return { made, closed, saves, list, show };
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
  it("saves the name, the folder and the letters shown, and hands on the project made", async () => {
    const { made, saves } = open(() => MADE);
    await fill(" Willow ", " ~/willow ");
    const shown = [field("Letters")?.value, hint()];
    await press("Create project");
    expect([shown, saves().map((s) => s.body), made]).toEqual([
      ["WL", "Its tasks will be WL-1, WL-2 and so on."],
      [{ name: "Willow", folder: "~/willow", prefix: "WL" }],
      [expect.objectContaining({ id: MADE.projectId, name: "Willow" })],
    ]);
  });

  it("opens on the name and folder it is given, which saves though agents run under the name", async () => {
    const start = { name: "Willow", folder: "/home/ana/willow" };
    const { made, saves, show } = open(() => MADE, suggests("WL"), start);
    show([["Willow", [1]]]);
    await settle();
    await press("Create project");
    expect([alerts(), saves().map((s) => s.body), made.length]).toEqual([
      [],
      [{ ...start, prefix: "WL" }],
      1,
    ]);
  });

  it("refuses the name it is given once it is saved, and another that agents run under", async () => {
    const { saves, show } = open(() => MADE, noLetters, { name: "Willow", folder: "/willow" });
    show([["Willow", [1]]], [1, "Willow", "grp_Willow"]);
    await press("Create project");
    const saved = alerts();
    show([
      ["Willow", [1]],
      ["wren", [2]],
    ]);
    type("Name", "wren");
    await press("Create project");
    expect([saved, alerts(), saves()]).toEqual([
      ["Willow is already in the list."],
      ["wren is already in the list."],
      [],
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

  it("leaves the letters to the daemon where it hasn't suggested any for the name", async () => {
    const { saves } = open(() => MADE, noLetters);
    await fill("Willow", "~/willow");
    await press("Create project");
    expect(saves().map((s) => s.body)).toEqual([{ name: "Willow", folder: "~/willow" }]);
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

  it("saves nothing with a mistake in a field, and goes to the first", async () => {
    const { list, saves } = open(() => MADE);
    list([1, "Lark"]);
    await fill("lark", "~/lark");
    type("Letters", "w");
    await press("Create project");
    const first = marked();
    type("Name", "wren");
    await press("Create project");
    expect([first, marked(), saves()]).toEqual([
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
      [["Letters"], "Letters", "Bazhen suggests them from the name."],
      [["Name"], "Name"],
      ["taken"],
    ]);
  });

  it("asks again under the same key after no answer, though the list has the name by then", async () => {
    const replies = [() => refused(null, "no answer"), () => MADE];
    const { made, list, saves } = open(() => replies.shift()?.());
    await fill("Willow", "~/willow");
    await press("Create project");
    const said = alerts();
    list([9, "Willow"]);
    await press("Create project");
    const [first, again] = saves();
    expect([said, again, made.length]).toEqual([["no answer"], first, 1]);
  });

  it("asks again under the same key though its letters were suggested since", async () => {
    const replies = [() => refused(null, "no answer"), () => MADE];
    const { saves } = open(() => replies.shift()?.());
    type("Name", "Willow");
    type("Folder", "~/willow");
    await press("Create project");
    await settle();
    const shown = field("Letters")?.value;
    await press("Create project");
    const [first, again] = saves();
    expect([shown, first?.body, again]).toEqual([
      "WL",
      { name: "Willow", folder: "~/willow" },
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
    const { saves } = open(
      () => replies.shift()?.(),
      () => suggests(free)(),
    );
    await fill("Willow", "~/willow");
    await press("Create project");
    await settle();
    const seen = [field("Letters")?.value, alerts()];
    await press("Create project");
    expect([...seen, saves().map((s) => s.body)]).toEqual([
      "WI",
      ["taken"],
      ["WL", "WI"].map((prefix) => ({ name: "Willow", folder: "~/willow", prefix })),
    ]);
  });

  it("saves with the letters suggested where those typed were emptied and not left", async () => {
    const { saves } = open(() => MADE);
    await fill("Willow", "~/willow");
    type("Letters", "wi");
    type("Letters", "");
    await press("Create project");
    expect(saves().map((s) => s.body)).toEqual([
      { name: "Willow", folder: "~/willow", prefix: "WL" },
    ]);
  });

  it("can't be left while it saves", async () => {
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
