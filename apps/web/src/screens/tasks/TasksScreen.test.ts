// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import type { ListedTask } from "../../subjects/task-list.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { rowsBody } from "../../shell/projects.fixture.ts";
import { NOW, ago } from "../fleet/fleet.fixture.ts";
import { fakeSight } from "../list/list-end.fixture.ts";
import { answersTasks, listedTasks, type Stood } from "./board.fixture.ts";
import { BoardChoicesProvider } from "./choices.tsx";
import { answerOf, foundTask, lineIn, namedTask } from "../../subjects/search.fixture.ts";
import type { Search } from "../../subjects/search.ts";
import { pressKey, searching, typedNow, typeIn } from "../search/search-box.fixture.ts";
import { switchTo, switchedTo } from "../list/project-switch.fixture.ts";
import { TasksScreen } from "./TasksScreen.tsx";
import { availableTask, finishedTask, heldTask, pageAgent } from "./tasks.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let sight: ReturnType<typeof fakeSight>;
beforeEach(() => {
  sight = fakeSight();
});
let unmount = () => {};
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
});

const LARK = wireId("agent", 1);
const SYNC = { ...heldTask(wireId("task", 1), [LARK]), title: "Sync" };
const IMPORT = { ...availableTask(wireId("task", 2)), title: "Import", project: "lark" };
const STOOD: Stood = { held: [SYNC], available: [IMPORT] };
const AGENT = {
  ...pageAgent(LARK, { label: "@lark-1", needsYou: true }),
  headline: null,
  name: "lark-1",
  stateChangedAt: ago(240),
  project: "lark",
  harness: "claude-code",
  shells: { total: 0, busy: 0 },
  pinned: false,
  startOverdueAt: null,
  startPhase: null,
  remote: false,
  contextUsedPercent: null,
  background: null,
  model: null,
  labels: { preset: "worker" },
};
const FLEET = {
  fields: { liveCount: 1 },
  lists: { groups: [], agents: [AGENT] },
};

const TOO_LARGE = "this view is too large for the daemon to send";
const FLEET_FAILED = `Couldn't read the fleet: ${TOO_LARGE}`;

const SCREEN = createElement(TasksScreen, { now: NOW });

/** What the live view says of `stood`: the tasks that go on now, and those finished lately. */
const viewOf = ({ held = [], available = [], putOff = [], finished = [] }: Stood) => ({
  fields: {
    heldCount: held.length,
    availableCount: available.length,
    putOffCount: putOff.length,
    finishedCount: finished.length,
  },
  lists: {
    held: [...held],
    available: [...available],
    putOff: [...putOff],
    finished: [...finished],
  },
});

/** Presses the button, or picks the choice, that ends with `says`. */
const press = (says: string) =>
  act(async () => {
    const buttons = [...document.querySelectorAll<HTMLElement>("button, [role=option]")];
    const button = buttons.find((e) => e.textContent?.endsWith(says));
    if (button === undefined) throw new Error(`nothing says "${says}"`);
    button.click();
  });

type Asked = Readonly<Record<string, string>>;

const askedIn = (path: string): Asked =>
  Object.fromEntries(new URL(path, "http://bazhen").searchParams);

/** The screen over a daemon that has `tasks`, two to a page. */
async function screen(stood: Stood = STOOD) {
  const daemon: {
    tasks: readonly ListedTask[];
    fails: string | null;
    /** What a search finds for what its address asks. */
    finds: (query: Asked) => Search;
  } = { tasks: listedTasks(stood), fails: null, finds: () => answerOf([]) };
  const fake = fakeSubjects((path) => {
    if (path.startsWith("/v1/search?")) return daemon.finds(askedIn(path));
    if (!path.startsWith("/v1/tasks?")) return { eventIds: [] };
    if (daemon.fails !== null) throw new Error(daemon.fails);
    return answersTasks(daemon.tasks, 2)(path);
  });
  const element = document.createElement("div");
  document.body.append(element);
  const root = createRoot(element);
  const { host } = fakeHost();
  /** Draws the screen, or a page with none in its place. */
  const draw = (centre: ReactNode) => {
    const kept = createElement(BoardChoicesProvider, null, centre);
    const projects = createElement(ProjectsProvider, null, kept);
    const page = createElement(HostContext, { value: host }, projects);
    return act(async () => root.render(createElement(fake.Provide, null, page)));
  };
  await draw(SCREEN);
  const projects = rowsBody([
    [1, "lark"],
    [2, "fern"],
  ]);
  for (const s of fake.sent) {
    if (s.type === "open" && s.view === "work.projects") act(() => fake.view(s.sub, projects));
  }
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  /** Sends the live view of the tasks. */
  const tell = (now: Stood = stood, at = 1) =>
    act(async () => fake.view(fake.subOf("work.tasks"), viewOf(now), at));
  const fleet = (body: ViewBody = FLEET) => act(async () => fake.view(fake.subOf("agents"), body));
  /** Each part drawn, by its heading, with its tasks' titles. */
  const drawn = () =>
    [...element.querySelectorAll(".list-section")].map((section) => [
      section.querySelector("h2")?.textContent,
      ...[...section.querySelectorAll(".task-row-title")].map((e) => e.textContent),
    ]);
  const errors = () =>
    [...element.querySelectorAll(".error-state-message")].map((e) => e.textContent);
  const said = () => element.querySelector(".search-results > p:not([aria-live])")?.textContent;
  const who = () => [...element.querySelectorAll(".task-row-who")].map((e) => e.textContent);
  /** The queries the tasks were asked for with since the last time this was read. */
  let read = 0;
  const asked = () => {
    const paths = fake.sent.flatMap((s) => (s.type === "get" ? [s.path] : []));
    const now = paths.filter((path) => path.startsWith("/v1/tasks?")).slice(read);
    read += now.length;
    return now.map((path) => path.slice("/v1/tasks?".length));
  };
  const pane = () => element.querySelector<HTMLElement>(".bz-scroll-pane");
  const top = () => pane()?.scrollTop;
  const scrollTo = (to: number) =>
    act(() => {
      pane()?.scrollTo(0, to);
      pane()?.dispatchEvent(new Event("scroll"));
    });
  return {
    element,
    fake,
    daemon,
    draw,
    tell,
    fleet,
    drawn,
    errors,
    said,
    who,
    asked,
    scrollTo,
    top,
  };
}

/** The titles the screen opens with while its one agent, and so the rail, is in `project`. */
const startIn = async (project: string) => {
  const fern = { ...availableTask(wireId("task", 2)), title: "Import", project: "fern" };
  const none = { ...availableTask(wireId("task", 4)), title: "Tidy up" };
  const { tell, fleet, drawn } = await screen({ held: [SYNC], available: [fern, none] });
  const groups = [{ id: "one", environmentId: wireId("env", 1), project, agentIds: [LARK] }];
  await tell();
  await fleet({ ...FLEET, lists: { ...FLEET.lists, groups } });
  const titles = drawn().flatMap(([, ...tasks]) => tasks);
  unmount();
  return titles;
};

const DONE = Array.from({ length: 5 }, (_, n) =>
  finishedTask(wireId("task", 10 + n), { title: `Done ${n}`, project: "lark" }),
);

const FOUND = [namedTask(1, "Sync")];

/** What a search finds of the tasks of a state in a project. */
const SYNCS: Readonly<Record<string, Search>> = {
  "undefined in lark": answerOf([], { names: FOUND, elsewhere: [{ project: "fern", count: 3 }] }),
  "undefined in undefined": answerOf([], { names: FOUND }),
};

const syncsFor = ({ state, project }: Asked) => SYNCS[`${state} in ${project}`] ?? answerOf([]);

describe("TasksScreen", () => {
  it("draws no task until it can name the agents on it, then each where it stands", async () => {
    const { tell, fleet, drawn, errors, who } = await screen();
    await tell();
    expect(drawn()).toEqual([]);
    await fleet();
    expect([drawn(), who(), errors()]).toEqual([
      [
        ["In progress", "Sync"],
        ["Available", "Import"],
      ],
      ["@lark-1"],
      [],
    ]);
  });

  it("asks for what goes on now, the five done last, and how many there are", async () => {
    const { tell, fleet, asked } = await screen();
    await tell();
    await fleet();
    expect(asked()).toEqual([
      "list=held&project=lark",
      "list=available&project=lark",
      "list=done&project=lark&limit=5",
      "project=lark&limit=1",
    ]);
  });

  it("starts in the rail's project, which can be No project", async () => {
    expect([await startIn("lark"), await startIn("fern"), await startIn("")]).toEqual([
      ["Sync"],
      ["Import"],
      ["Tidy up"],
    ]);
  });

  it("draws every task there is once asked, a page more each time an end comes near", async () => {
    const { tell, fleet, drawn } = await screen({ ...STOOD, finished: DONE });
    await tell({ ...STOOD });
    await fleet();
    await press("All 7 tasks");
    const seen = [drawn().at(-1)];
    await sight.reachEnds();
    seen.push(drawn().at(-1));
    await sight.reachEnds();
    seen.push(drawn().at(-1));
    expect(seen.map((part) => part?.join())).toEqual([
      "Done,Done 0,Done 1",
      "Done,Done 0,Done 1,Done 2,Done 3",
      "Done,Done 0,Done 1,Done 2,Done 3,Done 4",
    ]);
  });

  it("goes back from every task to what it opened with", async () => {
    const { tell, fleet, drawn } = await screen({ ...STOOD, finished: DONE });
    await tell({ ...STOOD });
    await fleet();
    const first = drawn();
    await press("All 7 tasks");
    const all = drawn();
    await press("In progress and lately done");
    expect([first.at(-1)?.[0], all.at(-1)?.[0], drawn()]).toEqual(["Done lately", "Done", first]);
    await press("All 7 tasks");
  });

  it("moves a task to its new part as the live view says it changed", async () => {
    const { daemon, tell, fleet, drawn } = await screen();
    await tell();
    await fleet();
    const now: Stood = {
      available: [IMPORT],
      finished: [{ ...DONE[0]!, id: SYNC.id, title: "Sync" }],
    };
    daemon.tasks = listedTasks(now);
    await tell(now, 2);
    expect(drawn()).toEqual([
      ["Available", "Import"],
      ["Done lately", "Sync"],
    ]);
  });

  it("asks for one state's tasks, or those of a time in every state, once chosen", async () => {
    const { tell, fleet, asked, drawn } = await screen({ ...STOOD, finished: DONE });
    await tell({ ...STOOD });
    await fleet();
    asked();
    await press("Any state");
    await press("Done");
    const state = [asked(), drawn()];
    await press("State: Done");
    await press("Any state");
    asked();
    await press("Any time");
    await press("Last 7 days");
    const times = asked().map((query) => new URLSearchParams(query));
    expect([state, times.map((query) => [query.get("list"), query.has("since")])]).toEqual([
      [["list=done&project=lark"], [["Done", "Done 0", "Done 1"]]],
      ["held", "available", "done", "putOff", "cancelled"].map((list) => [list, true]),
    ]);
  });

  it("is as it was left once a task's page has given its place back", async () => {
    const { draw, tell, fleet, scrollTo, top, element, drawn } = await screen({
      ...STOOD,
      finished: DONE,
    });
    await tell({ ...STOOD });
    await fleet();
    switchTo("All projects");
    await act(async () => {});
    await press("All 7 tasks");
    await sight.reachEnds();
    scrollTo(640);
    const left = drawn();
    await draw(null);
    expect(element.querySelector(".list-page")).toBeNull();
    await draw(SCREEN);
    expect([switchedTo(), drawn(), top()]).toEqual(["All projects", left, 640]);
    expect(left.at(-1)).toHaveLength(5);
  });

  it("starts at its top once it is narrowed another way", async () => {
    const { tell, fleet, scrollTo, top } = await screen();
    await tell();
    await fleet();
    scrollTo(640);
    await press("Any state");
    await press("Available");
    expect(top()).toBe(0);
  });

  it("still draws the tasks when the fleet can't be had, and says so", async () => {
    const { fake, tell, drawn, errors } = await screen();
    await tell();
    await act(async () => fake.gone(fake.subOf("agents"), "too_large"));
    expect([drawn(), errors()]).toEqual([
      [
        ["In progress", "Sync"],
        ["Available", "Import"],
      ],
      [FLEET_FAILED],
    ]);
  });

  it("says why there are no tasks when they can't be read, and reads them once asked again", async () => {
    const { daemon, tell, fleet, drawn, errors } = await screen();
    daemon.fails = "couldn't reach the daemon";
    await tell();
    await fleet();
    const failed = [drawn(), errors()];
    daemon.fails = null;
    await press("Retry");
    expect([failed, drawn().length, errors()]).toEqual([
      [[], ["Couldn't read the tasks: couldn't reach the daemon"]],
      2,
      [],
    ]);
  });

  it("says that the tasks aren't kept up to date where the live view can't be had", async () => {
    const { fake, fleet, drawn, errors } = await screen();
    await fleet();
    await act(async () => fake.gone(fake.subOf("work.tasks"), "too_large"));
    expect([drawn().length, errors()]).toEqual([
      2,
      [`Couldn't keep the tasks up to date: ${TOO_LARGE}`],
    ]);
  });

  it("keeps the names of the agents once the fleet it had read fails, and says so", async () => {
    const { fake, tell, fleet, who, errors } = await screen();
    await tell();
    await fleet();
    await act(async () => fake.gone(fake.subOf("agents"), "too_large"));
    expect([who(), errors()]).toEqual([["@lark-1"], [FLEET_FAILED]]);
  });

  it("shows the tasks that have the words typed, in place of its parts until the box is empty", async () => {
    const { daemon, tell, fleet, drawn, said } = await screen();
    const asked: Asked[] = [];
    daemon.finds = (query) => {
      asked.push(query);
      return answerOf([foundTask(2, "Import", "text", lineIn(2, "plan.md", "It has to sync."))], {
        names: [namedTask(1, "Sync, long done")],
      });
    };
    await tell();
    expect(typedNow()).toBeUndefined();
    await fleet();
    const first = drawn();
    await typeIn("sync");
    expect([asked, said(), drawn()]).toEqual([
      [{ find: "sync", project: "lark", of: "tasks" }],
      "1 name, and 1 task whose text has it.",
      [
        ["Names", "Sync, long done"],
        ["In the text", "Import"],
      ],
    ]);
    await typeIn("");
    expect([drawn(), said()]).toEqual([first, undefined]);
  });

  it("searches by the state and the time chosen, and leads out of them and of the project", async () => {
    const { daemon, tell, fleet, drawn, said } = await screen();
    const asked: Asked[] = [];
    daemon.finds = (query) => {
      asked.push(query);
      return syncsFor(query);
    };
    await tell();
    await fleet();
    await press("Any state");
    await press("Put off");
    await press("Any time");
    await press("Today");
    await typeIn("sync");
    const since = new Date(new Date(NOW).setHours(0, 0, 0, 0)).toISOString();
    expect(asked[0]).toEqual({
      find: "sync",
      project: "lark",
      of: "tasks",
      state: "put_off",
      since,
    });
    expect(said()).toBe(
      "No task in that state from that time has “sync”, in lark or any other project. 1 of any state and time",
    );
    await press("1 of any state and time");
    await searching();
    expect([said(), drawn()]).toEqual(["1 name. 3 more in other projects", [["Names", "Sync"]]]);
    await press("3 more in other projects");
    await searching();
    expect([asked.at(-1), switchedTo()]).toEqual([{ find: "sync", of: "tasks" }, "All projects"]);
  });

  it("is at what was found once a task's page has given its place back", async () => {
    const { daemon, draw, tell, fleet, drawn, scrollTo, top } = await screen();
    let count = 0;
    daemon.finds = () => answerOf([foundTask(1, `Found ${(count += 1)}`)]);
    await tell();
    await fleet();
    scrollTo(320);
    await typeIn("sync");
    expect(top()).toBe(0);
    scrollTo(640);
    await draw(null);
    await draw(SCREEN);
    await searching();
    expect([typedNow(), drawn(), top()]).toEqual(["sync", [["In the text", "Found 1"]], 640]);
  });

  it("leads by the arrows from its box to what was found, and back", async () => {
    const { daemon, tell, fleet } = await screen();
    daemon.finds = () => answerOf([foundTask(1, "One"), foundTask(2, "Two")]);
    await tell();
    await fleet();
    await typeIn("sync");
    expect([pressKey("ArrowDown", true), pressKey("ArrowDown"), pressKey("ArrowUp")]).toEqual([
      "One",
      "Two",
      "One",
    ]);
    expect(pressKey("ArrowUp")).toBe("the box");
  });
});
