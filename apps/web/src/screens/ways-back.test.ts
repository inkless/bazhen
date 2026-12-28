// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createApp } from "../app.tsx";
import { fakeHost } from "../host/host.fixture.ts";
import { agentBody, wireCard } from "./agent/agent.fixture.ts";
import { fleetBody, wireAgent } from "./fleet/fleet.fixture.ts";
import { TOLD } from "./presets/agent-text.fixture.ts";
import { PICTURE, fileAt, shelving } from "./task-files/task-files.fixture.ts";
import { settle } from "./tasks/forms.fixture.ts";
import { navigate } from "../shell/router.tsx";
import type { Route } from "../shell/routes.ts";
import { LEAD, presetDefinition, presetsAnswer } from "../subjects/presets.fixture.ts";
import { START_TEXTS } from "../subjects/start-texts.fixture.ts";
import { type Serve, fakeSubjects, wireId } from "../subjects/subjects.fixture.ts";
import { fakeCanvas } from "../terminal/canvas.fixture.ts";
import { fakeStreams } from "../terminal/terminal.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const ID = wireId("agent", 1);
const AGENT: Route = { name: "agent", id: ID };
const FOLDER = "tasks/LK-214";
const file = (name: string): Route => ({ name: "notebook-file", path: `${FOLDER}/${name}` });

const shelf = shelving(
  [fileAt("design.md"), fileAt("notes.md"), fileAt("shot.txt"), fileAt("cart.png")],
  {
    "design.md": "See [the shot](shot.txt) and [the cart](cart.png).",
    "notes.md": "Notes",
    "shot.txt": "A shot",
    "cart.png": PICTURE,
  },
);
const ANSWERS: Readonly<Record<string, unknown>> = {
  [`/v1/agents/${ID}/told`]: TOLD.changed,
  "/v1/presets/texts": START_TEXTS,
  "/v1/presets": presetsAnswer([LEAD, presetDefinition("worker", { title: "Worker" })]),
};
const answer = (path: string) => ANSWERS[path] ?? shelf(path);

const VIEWS: Readonly<Record<string, ReturnType<Serve>>> = {
  agents: { body: fleetBody([wireAgent(1, { name: "ada" })]) },
  agent: { body: agentBody({ card: wireCard({ name: "ada", labels: { role: "lead" } }) }) },
};

let root: Root | undefined;
/** The whole app in a window `width` wide, at the page's address, as a load of it draws it. */
async function load(width: number) {
  act(() => root?.unmount());
  document.body.replaceChildren();
  Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
  const { stores } = fakeSubjects(answer, ({ view }) => VIEWS[view]);
  const { Root, Page } = createApp(stores.client, fakeHost().host, fakeStreams({ screen: "" }));
  root = createRoot(document.body.appendChild(document.createElement("div")));
  act(() => root?.render(createElement(Root, null, createElement(Page))));
  await settle();
}

const WIDE = 1400;
const COMPACT = 400;

class LoadedFont {
  load() {
    return Promise.resolve(this);
  }
}

beforeEach(() => {
  window.history.replaceState(null, "", "/tasks");
  fakeCanvas();
  vi.stubGlobal("FontFace", LoadedFont);
  const fonts = Object.assign(new EventTarget(), { add: () => undefined });
  Object.defineProperty(document, "fonts", { configurable: true, value: fonts });
});
afterEach(() => {
  act(() => root?.unmount());
  root = undefined;
  document.body.replaceChildren();
  window.history.replaceState(null, "", "/");
  Reflect.deleteProperty(document, "fonts");
  vi.restoreAllMocks();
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
    await follow("MDnotes.md");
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
    await follow("MDnotes.md");
    await follow("MDdesign.md");
    expect([other, back, pane()?.scrollTop]).toEqual([0, 420, 0]);
  });
});

/** What is open over the page, by its name. */
const over = () => document.querySelector('[role="dialog"]')?.getAttribute("aria-label");
const state = () => [over(), window.location.pathname, pane()?.scrollTop];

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
    await follow("PNGcart.png");
    expect(state().slice(0, 2)).toEqual([undefined, `/notebook/${FOLDER}/cart.png`]);
    expect(await backToTheEnd()).toEqual(["Back to @ada", `/agents/${ID}`]);
  });
});
