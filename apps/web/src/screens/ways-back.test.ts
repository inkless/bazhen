// @vitest-environment happy-dom
import { treeRoom } from "@bazhen/web-ui/page-tree.fixture.ts";
import { act, createElement } from "react";
import { array, assert, asyncProperty, constantFrom } from "fast-check";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createApp } from "../app.tsx";
import { fakeHost } from "../host/host.fixture.ts";
import { agentBody, wireCard } from "./agent/agent.fixture.ts";
import { fleetBody, tasksBody, wireAgent } from "./fleet/fleet.fixture.ts";
import { TOLD } from "./presets/agent-text.fixture.ts";
import { PICTURE, fileAt, shelving } from "./task-files/task-files.fixture.ts";
import { settle } from "./tasks/forms.fixture.ts";
import { followOpenFiles } from "../shell/open-files.ts";
import { followSteps, navigate, navigateInstead } from "../shell/router.tsx";
import { rowsBody } from "../shell/projects.fixture.ts";
import { type Route, pathOf } from "../shell/routes.ts";
import { LEAD, presetDefinition, presetsAnswer } from "../subjects/presets.fixture.ts";
import { WEEK } from "../subjects/spending.fixture.ts";
import { START_TEXTS } from "../subjects/start-texts.fixture.ts";
import { type Serve, fakeSubjects, wireId } from "../subjects/subjects.fixture.ts";
import { fakeCanvas } from "../terminal/canvas.fixture.ts";
import { fakeStreams } from "../terminal/terminal.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const ID = wireId("agent", 1);
/** An agent whose own folder is as the first one's. */
const OTHER = wireId("agent", 2);
const AGENT: Route = { name: "agent", id: ID };
const FOLDER = "tasks/LK-214";
const file = (name: string): Route => ({ name: "notebook-file", path: `${FOLDER}/${name}` });

const FILES = ["back.md", "design.md", "notes.md", "shot.txt", "cart.png"].map((path) =>
  fileAt(path),
);
/** Those there are now. */
const listed = [...FILES];
const shelf = shelving(listed, {
  "design.md": "See [the shot](shot.txt) and [the cart](cart.png).",
  "notes.md": "Notes",
  "shot.txt": "A shot",
  "cart.png": PICTURE,
  "back.md": "See [the design](design.md).",
});
const ANSWERS: Readonly<Record<string, unknown>> = {
  [`/v1/agents/${ID}/told`]: TOLD.changed,
  "/v1/presets/texts": START_TEXTS,
  "/v1/spending?days=7&limit=10": WEEK,
  "/v1/spending?days=7&limit=1": WEEK,
  "/v1/presets": presetsAnswer([LEAD, presetDefinition("worker", { title: "Worker" })]),
};
const answer = (path: string) => ANSWERS[path] ?? shelf(path);

const VIEWS: Readonly<Record<string, ReturnType<Serve>>> = {
  agents: { body: fleetBody([wireAgent(1, { name: "ada" }), wireAgent(2, { name: "bo" })]) },
  "work.projects": { body: rowsBody([[1, "lark"]]) },
  "work.assignments": { body: tasksBody({}) },
};
const AGENTS: Readonly<Record<string, string>> = { [ID]: "ada", [OTHER]: "bo" };
/** The page of the agent `id`. */
function agentView(id: string): ReturnType<Serve> {
  const labels = { preset: "lead" };
  return { body: agentBody({ card: wireCard({ id, name: AGENTS[id] ?? "", labels }) }) };
}

let root: Root | undefined;
let sent: ReturnType<typeof fakeSubjects>["sent"] = [];
/** The files the person was said to open since the last load. */
const saidOpened = () =>
  sent.flatMap((one) =>
    one.type === "act" && one.path === "/v1/notebook-opened" ? [Object.values(one.body)[0]] : [],
  );
/** The whole app in a window `width` wide, at the page's address, as a load of it draws it. */
async function load(width: number) {
  act(() => root?.unmount());
  document.body.replaceChildren();
  Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
  const { stores, sent: asked } = fakeSubjects(answer, ({ view, args }) =>
    view === "agent" ? agentView(String(args["id"])) : VIEWS[view],
  );
  sent = asked;
  const { Root, Page } = createApp(stores.client, fakeHost().host, fakeStreams({ screen: "" }));
  const page = document.body.appendChild(document.createElement("div"));
  page.id = "root";
  root = createRoot(page);
  act(() => root?.render(createElement(Root, null, createElement(Page))));
  await settle();
}

const WIDE = 1400;
const COMPACT = 400;
/** About as wide as the rail. */
const RAIL = 250;

class LoadedFont {
  load() {
    return Promise.resolve(this);
  }
}

let stop = () => {};
let stopSteps = () => {};
let takeRoom: () => void;
beforeEach(() => {
  takeRoom = treeRoom();
  window.history.replaceState(null, "", "/tasks");
  stopSteps = followSteps();
  stop = followOpenFiles();
  fakeCanvas();
  // The room a terminal and its Details have. A tree draws no row without a width.
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(function (
    this: HTMLElement,
  ) {
    return this.matches(".bz-shell-centre") ? WIDE - RAIL : WIDE;
  });
  vi.stubGlobal("FontFace", LoadedFont);
  const fonts = Object.assign(new EventTarget(), { add: () => undefined });
  Object.defineProperty(document, "fonts", { configurable: true, value: fonts });
});
afterEach(() => {
  stop();
  stopSteps();
  listed.splice(0, listed.length, ...FILES);
  act(() => root?.unmount());
  root = undefined;
  document.body.replaceChildren();
  window.history.replaceState(null, "", "/");
  Reflect.deleteProperty(document, "fonts");
  vi.restoreAllMocks();
  takeRoom();
  vi.unstubAllGlobals();
});

const go = async (to: Route) => {
  act(() => navigate(to));
  await settle();
};
/** Follows the link drawn as `words` on the page, in its Details too. */
async function follow(words: string) {
  const links = [...document.querySelectorAll<HTMLElement>(":is(main, aside) a")];
  const link = links.find(({ textContent }) => textContent === words);
  if (link === undefined) throw new Error(`no link "${words}"`);
  link.focus();
  act(() => link.click());
  await settle();
}
const wayBack = () => document.querySelector<HTMLElement>("main .bz-way-back");
/** Presses each way back until there is none, and answers what each said, then where that ends. */
async function backToTheEnd() {
  const said: (string | null)[] = [];
  for (let way = wayBack(); way !== null && said.length < 10; way = wayBack()) {
    said.push(way.textContent);
    act(() => way?.click());
    await settle();
  }
  return [...said, window.location.pathname];
}

/** Does what takes the history a step back, and waits until it has. */
async function stepBack(by: () => void) {
  const gone = new Promise((done) => window.addEventListener("popstate", done, { once: true }));
  await act(async () => {
    by();
    await gone;
  });
  await settle();
}

const pane = () => document.querySelector<HTMLElement>(".reader .bz-scroll-pane");

const TOLD_PAGE: Route = { name: "presets", show: { of: "agent", id: ID } };
const presetAt = (key: string): Route => ({ name: "presets", show: { of: "preset", key } });

describe("the way back from what agents start with", () => {
  it("is the agent it was opened from, after any number of presets and a reload", async () => {
    await load(WIDE);
    await go(AGENT);
    await go(TOLD_PAGE);
    await follow("Worker");
    await follow("Reminders");
    await load(WIDE);
    expect(await backToTheEnd()).toEqual(["agent @ada", `/agents/${ID}`]);
  });

  it("is Settings from there, whose own goes on to where that was opened from", async () => {
    await load(WIDE);
    await go(AGENT);
    await go({ name: "settings" });
    await go(presetAt("lead"));
    await follow("Worker");
    expect(await backToTheEnd()).toEqual(["Settings", "Back", `/agents/${ID}`]);
  });

  it("is the page that what agents spent was opened from, or Settings by its address", async () => {
    await load(WIDE);
    await go({ name: "spending" });
    const fromTasks = await backToTheEnd();
    await go({ name: "settings" });
    await go({ name: "spending" });
    const fromSettings = await backToTheEnd();
    window.history.replaceState(null, "", "/spending");
    await load(WIDE);
    expect([fromTasks, fromSettings, await backToTheEnd()]).toEqual([
      ["Tasks", "/tasks"],
      ["Settings", "Back", "/tasks"],
      ["Settings", "Back", "/needs-you"],
    ]);
  });

  it("ends at Needs you from a preset opened by its address", async () => {
    window.history.replaceState(null, "", "/presets/lead");
    await load(WIDE);
    expect(await backToTheEnd()).toEqual(["Settings", "Back", "/needs-you"]);
  });

  it("is the agent in a compact window, over the list from a page of it", async () => {
    await load(COMPACT);
    await go(AGENT);
    await go(TOLD_PAGE);
    const once = await backToTheEnd();
    await go(TOLD_PAGE);
    await go(presetAt("worker"));
    expect([once, await backToTheEnd()]).toEqual([
      ["agent @ada", `/agents/${ID}`],
      ["What agents start with", "agent @ada", `/agents/${ID}`],
    ]);
  });
});

describe("the way back from a file of the notebook", () => {
  it("is the page whose link opened it, and for one picked in the list where that page's went", async () => {
    await load(WIDE);
    await go(AGENT);
    await go(file("design.md"));
    await follow("the shot");
    await load(WIDE);
    const byLink = await backToTheEnd();
    await go(file("design.md"));
    await follow("the shot");
    await follow("notes.md");
    expect([byLink, await backToTheEnd()]).toEqual([
      ["Back to design.md", "Back to @ada", `/agents/${ID}`],
      ["Back to @ada", `/agents/${ID}`],
    ]);
  });

  it("has the page scrolled to where its link was followed, once", async () => {
    await load(WIDE);
    await go(file("design.md"));
    pane()?.scrollTo(0, 420);
    await follow("the shot");
    const other = pane()?.scrollTop;
    await follow("Back to design.md");
    const back = pane()?.scrollTop;
    await follow("notes.md");
    await follow("design.md");
    expect([other, back, pane()?.scrollTop]).toEqual([0, 420, 0]);
  });
});

/** What is open over the page, by its name. */
const over = () => document.querySelector('[role="dialog"]')?.getAttribute("aria-label");
const state = () => [over(), window.location.pathname, pane()?.scrollTop];

/** Presses Ctrl+Shift with the bracket for `by`, and waits until the page has stepped. */
const stepByKey = (by: -1 | 1) =>
  stepBack(() => {
    const code = by < 0 ? "BracketLeft" : "BracketRight";
    const init = { code, key: "x", ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true };
    (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", init));
  });
/** Whether the cursor is in the agent's own terminal. */
const isTyping = () =>
  document.activeElement?.matches(".docked-room-main .xterm-helper-textarea") === true;

/** Where the steps from a page lead, and whether the cursor is in a terminal there. */
const AT_AGENT = ["agents", true];
const AT_NEEDS = ["needs-you", false];
const AT_PAGE = ["notebook", false];

type Opening = {
  readonly from: string;
  readonly open: () => Promise<void>;
  readonly steps: readonly (-1 | 1)[];
  readonly seen: readonly (typeof AT_AGENT)[];
};
const THERE_AND_BACK = { steps: [-1, 1, -1], seen: [AT_AGENT, AT_PAGE, AT_AGENT] } as const;
/** Each way to come from the agent's page to a file in the notebook. */
const OPENINGS: readonly Opening[] = [
  {
    from: "its Details",
    open: async () => {
      await press('.agent-with-task li a[href$="design.md"]', "");
      await follow("Open in the notebook");
    },
    ...THERE_AND_BACK,
  },
  {
    from: "a link in its terminal, or Go to",
    open: () => go(file("design.md")),
    ...THERE_AND_BACK,
  },
  {
    from: "Needs you",
    open: async () => {
      await go({ name: "needs-you" });
      act(() => navigate(file("design.md"), { going: "into" }));
      await settle();
    },
    steps: [-1, -1, 1, 1, -1, -1],
    seen: [AT_NEEDS, AT_AGENT, AT_NEEDS, AT_PAGE, AT_NEEDS, AT_AGENT],
  },
];

describe("the keys Back and Forward", () => {
  it.each(OPENINGS)("go between an agent and a page opened from $from", async (way) => {
    await load(WIDE);
    await go(AGENT);
    await way.open();
    const seen = [];
    for (const by of way.steps) {
      await stepByKey(by);
      seen.push([window.location.pathname.split("/")[1], isTyping()]);
    }
    expect(seen).toEqual(way.seen);
  });

  it("close a picture over the page, by Back, and leave the page", async () => {
    await load(WIDE);
    await go(AGENT);
    await go(file("design.md"));
    await follow("the cart");
    const first = over();
    await stepByKey(-1);
    expect([first, state().slice(0, 2)]).toEqual([
      "cart.png",
      [undefined, `/notebook/${FOLDER}/design.md`],
    ]);
  });

  it("go through the pages one by one however the person moved, ways back among them", async () => {
    await load(WIDE);
    await go(AGENT);
    await go(file("design.md"));
    await follow("the shot");
    await follow("Back to design.md");
    await go({ name: "settings" });
    await go(BO);
    const passed = [];
    for (let n = 0; n < 5; n += 1) {
      await stepByKey(-1);
      passed.push(window.location.pathname);
    }
    const back = [...passed];
    for (let n = 0; n < 5; n += 1) await stepByKey(1);
    const design = `/notebook/${FOLDER}/design.md`;
    expect([back, window.location.pathname]).toEqual([
      ["/settings", design, `/notebook/${FOLDER}/shot.txt`, design, `/agents/${ID}`],
      `/agents/${OTHER}`,
    ]);
  });
});

describe("a picture a page of the notebook links to", () => {
  const AT = `/notebook/${FOLDER}/design.md`;

  it("opens over the page, which one step back or its button leaves as it was, and has its own from the list", async () => {
    await load(WIDE);
    await go(AGENT);
    await go(file("design.md"));
    pane()?.scrollTo(0, 420);
    await follow("the cart");
    const first = state();
    await stepBack(() => window.history.back());
    const back = state();
    await follow("the cart");
    await stepBack(() => document.querySelector<HTMLElement>('[aria-label="Close"]')?.click());
    expect([first, back, state()]).toEqual([
      ["cart.png", AT, 420],
      [undefined, AT, 420],
      [undefined, AT, 420],
    ]);
    await follow("cart.png");
    expect(state().slice(0, 2)).toEqual([undefined, `/notebook/${FOLDER}/cart.png`]);
    expect(await backToTheEnd()).toEqual(["Back to @ada", `/agents/${ID}`]);
  });
});

const BO: Route = { name: "agent", id: OTHER };
const inDetails = (name: string, id = ID): Route => ({
  name: "agent",
  id,
  file: `${FOLDER}/${name}`,
});

/** What the agent's Details show, by the page's address and by what is drawn: a file, or themselves. */
function details() {
  const aside = document.querySelector('[aria-label="Details"][role="complementary"]');
  if (aside === null) return [window.location.pathname, null];
  const open = aside.querySelector(".agent-file .reader-title, .agent-file h1")?.textContent;
  return [window.location.pathname, open?.match(/[a-z]+\.(?:md|txt|png)/)?.[0] ?? "Details"];
}
const at = (name: string, id = ID) => [`/agents/${id}/files/${FOLDER}/${name}`, name];
const themselves = (id = ID) => [`/agents/${id}`, "Details"];
const closed = (id = ID) => [`/agents/${id}`, null];

async function press(selector: string, words: string) {
  const all = [...document.querySelectorAll<HTMLElement>(selector)];
  const found = all.find(({ textContent }) => textContent?.startsWith(words));
  if (found === undefined) throw new Error(`no ${selector} "${words}"`);
  found.focus();
  act(() => found.click());
  await settle();
}
/** Opens the file `name` from the agent's own Details. */
const open = async (name: string, id = ID) => {
  await go({ name: "agent", id });
  await press(`.agent-with-task li a[href$="${name}"]`, "");
};
const flipDetails = async () => {
  const init = { code: "KeyB", key: "B", ctrlKey: true, shiftKey: true, altKey: true };
  act(() => void window.dispatchEvent(new KeyboardEvent("keydown", { ...init, bubbles: true })));
  await settle();
};
/** The tab that a compact window has open at an agent. */
const tab = () =>
  document.querySelector(".agent-tabs [aria-selected=true]")?.textContent?.split(",")[0];
const inFile = () => document.activeElement?.closest(".agent-file") !== null;
const backInBrowser = () => stepBack(() => window.history.back());

/** Each way to come to the first agent from elsewhere. */
const COMING: Readonly<Record<string, () => Promise<void>>> = {
  "the list of agents": () => press(`.agent-line[data-agent="${ID}"] .agent-line-open`, ""),
  "a link, a key, Go to or a notification": () => go(AGENT),
  "a page that has come to nothing": async () => {
    act(() => navigateInstead(AGENT));
    await settle();
  },
};

describe("the file last open in an agent's Details", () => {
  it("is open again as the person comes back, and Back in it leads to that agent's Details, for good", async () => {
    await load(WIDE);
    await open("design.md");
    await go(BO);
    const other = details();
    await go(AGENT);
    const again = details();
    await follow("Back");
    const back = details();
    await go(BO);
    await go(AGENT);
    expect([other, again, back, details()]).toEqual([
      themselves(OTHER),
      at("design.md"),
      themselves(),
      themselves(),
    ]);
  });

  it.each(Object.keys(COMING))("is come to by %s, and Details where none was", async (way) => {
    await load(WIDE);
    const seen = [];
    for (const before of [() => go(AGENT), () => open("notes.md")]) {
      await before();
      await go(BO);
      await COMING[way]?.();
      seen.push(details());
    }
    expect(seen).toEqual([themselves(), at("notes.md")]);
  });

  it("counts as opened when the person opens it, and not as it comes back by itself", async () => {
    await load(WIDE);
    await open("design.md");
    await go(BO);
    await go(AGENT);
    expect(details()).toEqual(at("design.md"));
    expect(saidOpened()).toEqual([`${FOLDER}/design.md`]);
    await follow("the shot");
    expect(saidOpened()).toEqual([`${FOLDER}/design.md`, `${FOLDER}/shot.txt`]);
  });

  it("is each agent's own", async () => {
    await load(WIDE);
    await open("design.md");
    await open("notes.md", OTHER);
    await go(AGENT);
    const first = details();
    await go(BO);
    expect([first, details()]).toEqual([at("design.md"), at("notes.md", OTHER)]);
  });

  it("has the one whose link opened it as its way back still, then Details", async () => {
    await load(WIDE);
    await open("design.md");
    await follow("the shot");
    await go({ name: "settings" });
    await go(BO);
    await go(AGENT);
    const seen = [details()];
    await follow("Back to design.md");
    seen.push(details());
    await follow("Back");
    expect([...seen, details()]).toEqual([at("shot.txt"), at("design.md"), themselves()]);
  });

  it("is one step of the browser's, which leads on to where the person was before", async () => {
    await load(WIDE);
    await open("design.md");
    await go(BO);
    const steps = window.history.length;
    await go(AGENT);
    const taken = window.history.length - steps;
    const seen = [];
    for (let n = 0; n < 3; n += 1) {
      await backInBrowser();
      seen.push(details());
    }
    expect([taken, seen]).toEqual([1, [themselves(OTHER), at("design.md"), themselves()]]);
    await go(BO);
    await go(AGENT);
    expect(details()).toEqual(themselves());
  });

  it("stays open as its agent is asked for", async () => {
    await load(WIDE);
    await open("design.md");
    const steps = window.history.length;
    await COMING["the list of agents"]?.();
    expect([details(), window.history.length - steps]).toEqual([at("design.md"), 0]);
  });

  it("gives way to Details once it is gone, and to what says so where its address was asked for", async () => {
    await load(WIDE);
    await open("notes.md");
    await go(BO);
    listed.splice(2, 1);
    await go(AGENT);
    const come = details();
    await go(inDetails("notes.md"));
    const said = document.querySelector(".agent-file .empty-state-title")?.textContent;
    expect([come, said]).toEqual([themselves(), "This agent has no such file now."]);
  });

  it("says so if it goes while the person has it open", async () => {
    await load(WIDE);
    await open("notes.md");
    await go(BO);
    await go(AGENT);
    listed.splice(2, 1);
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
    await settle();
    expect([
      window.location.pathname,
      document.querySelector(".agent-file .empty-state-title")?.textContent,
    ]).toEqual([at("notes.md")[0], "This agent has no such file now."]);
  });

  it("is open again once hidden Details are shown, there or at another visit, in no more steps", async () => {
    await load(WIDE);
    await open("design.md");
    await flipDetails();
    const seen = [details()];
    await flipDetails();
    seen.push(details());
    const steps = window.history.length;
    await flipDetails();
    await flipDetails();
    await flipDetails();
    await go(BO);
    const more = window.history.length - steps;
    await go(AGENT);
    seen.push(details());
    await flipDetails();
    expect([...seen, details(), more]).toEqual([
      closed(),
      at("design.md"),
      closed(),
      at("design.md"),
      1,
    ]);
  });

  it("waits under a compact window's terminal until its Details are opened", async () => {
    await load(COMPACT);
    await go(AGENT);
    await press(".agent-tabs [role=tab]", "Details");
    await press('.agent-with-task li a[href$="design.md"]', "");
    const seen = [details()[0]];
    await go(BO);
    await go(AGENT);
    seen.push(details()[0], tab());
    await press(".agent-tabs [role=tab]", "Details");
    seen.push(details()[0]);
    await follow("Back");
    seen.push(details()[0], tab());
    expect(seen).toEqual([
      at("design.md")[0],
      `/agents/${ID}`,
      "agent @ada",
      at("design.md")[0],
      `/agents/${ID}`,
      "Details",
    ]);
  });

  it("is the page, not the picture that was open over it", async () => {
    await load(WIDE);
    await open("design.md");
    await follow("the cart");
    const first = [over(), ...details()];
    await go(BO);
    await go(AGENT);
    const again = [over(), ...details()];
    await follow("the cart");
    await backInBrowser();
    await follow("Back");
    expect([first, again, details()]).toEqual([
      ["cart.png", ...at("design.md")],
      [undefined, ...at("design.md")],
      themselves(),
    ]);
  });

  it("keeps the one whose link opened it as pictures open over it and close", async () => {
    await load(WIDE);
    await open("back.md");
    await follow("the design");
    await follow("the cart");
    await backInBrowser();
    await go(BO);
    await go(AGENT);
    await follow("Back to back.md");
    expect(details()).toEqual(at("back.md"));
  });

  it("is forgotten by a reload, but for the one in the address", async () => {
    await load(WIDE);
    await open("design.md");
    await open("notes.md", OTHER);
    stop();
    await load(WIDE);
    stop = followOpenFiles();
    await go(AGENT);
    const first = details();
    await go(BO);
    expect([first, details()]).toEqual([themselves(), at("notes.md", OTHER)]);
  });

  it("doesn't come between a page and its way back, nor take the place of what that leads to", async () => {
    await load(WIDE);
    await open("notes.md");
    await go({ name: "needs-you" });
    act(() => navigate(file("design.md"), { going: "into" }));
    await settle();
    expect(await backToTheEnd()).toEqual(["Back to Needs you", "/needs-you"]);
  });

  it("leaves focus to the terminal of an agent come back to, and takes it as it is opened", async () => {
    await load(WIDE);
    await open("design.md");
    const seen = [inFile()];
    await go(BO);
    await go(AGENT);
    seen.push(inFile());
    await follow("the shot");
    expect([...seen, inFile()]).toEqual([true, false, true]);
  });

  it("leaves focus where the person has put it as hidden Details are shown with it", async () => {
    await load(WIDE);
    await open("design.md");
    await flipDetails();
    await go(BO);
    await go(AGENT);
    const elsewhere = document.querySelector<HTMLElement>('[aria-label="Rail"] button');
    elsewhere?.focus();
    await flipDetails();
    expect([details(), document.activeElement === elsewhere]).toEqual([at("design.md"), true]);
  });

  it("is what the agent is come back to with, and is left for good, however the person moved", async () => {
    await load(WIDE);
    const moves = array(constantFrom(...WALK), { minLength: 4, maxLength: 14 });
    await assert(
      asyncProperty(moves, async (made) => {
        const walk = walker();
        for (const move of made) await walk.take(move);
        for (const agent of [AGENT, BO]) await walk.leaveFor(agent);
        expect(walk.wrong).toEqual([]);
      }),
      { numRuns: 25 },
    );
  }, 30_000);
});

const WALK = [
  "ada",
  "bo",
  "tasks",
  "settings",
  "first file",
  "link",
  "way back",
  "back",
  "forward",
  "hide or show",
] as const;
type Step = (typeof WALK)[number];

/** The agent the page is at. */
const idOf = () => window.location.pathname.match(/^\/agents\/([^/]+)/)?.[1];

/** Someone going about, and what was wrong where they came to. */
function walker() {
  const wrong: unknown[] = [];
  /** What each agent's Details showed when last seen; null for an agent the browser went by unseen. */
  const last = new Map<string, unknown>();
  const see = (isByBrowser = false) => {
    const id = idOf();
    const [, shown] = details();
    if (id !== undefined && shown !== null) last.set(id, shown);
    else if (id !== undefined && isByBrowser) last.set(id, null);
  };
  const come = async (id: string) => {
    await go({ name: "agent", id });
    const [, shown] = details();
    const before = last.get(id) ?? (last.has(id) ? null : "Details");
    if (idOf() !== id || (shown !== null && before !== null && shown !== before)) {
      wrong.push({ id, before, came: details() });
    }
    see();
  };
  /** Follows the first link that `selector` finds in Details, if there is one. */
  const pressIn = async (selector: string) => {
    const link = document.querySelector<HTMLElement>(`aside.right-panel ${selector}`);
    act(() => link?.click());
    await settle();
    see();
  };
  /** As the browser does, which tells of no step where there is none to take. */
  const step = async (by: 1 | -1) => {
    act(() => window.history.go(by));
    await act(() => new Promise((done) => setTimeout(done)));
    await settle();
    see(true);
  };
  const steps: Readonly<Record<Step, () => Promise<void>>> = {
    ada: () => come(ID),
    bo: () => come(OTHER),
    tasks: () => go({ name: "tasks" }),
    settings: () => go({ name: "settings" }),
    "first file": () => pressIn(".agent-with-task > div:not([hidden]) li a"),
    link: () => pressIn(".agent-file .md a"),
    "way back": () => pressIn(".agent-file .bz-way-back"),
    back: () => step(-1),
    forward: () => step(1),
    "hide or show": async () => {
      await flipDetails();
      see();
    },
  };
  return {
    wrong,
    take: (move: Step) => steps[move](),
    /** Comes to `agent`, presses each way back in its Details, and comes again, to find them left. */
    leaveFor: async (agent: Route) => {
      await go({ name: "tasks" });
      await go(agent);
      if (details()[1] === null) await flipDetails();
      const passed = [details()];
      while (details()[1] !== "Details" && passed.length < 8) {
        await pressIn(".agent-file .bz-way-back");
        passed.push(details());
      }
      const left = window.location.pathname;
      await go({ name: "tasks" });
      await go(agent);
      if (passed.length > FILES.length || details()[1] !== "Details" || left !== pathOf(agent)) {
        wrong.push({ agent, passed, after: details() });
      }
    },
  };
}
