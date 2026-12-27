// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { AppKeysProvider } from "../../shell/keys/AppKeys.tsx";
import { NOTHING_SERVED } from "../../shell/keys/bindings.ts";
import { UNSERVED } from "../agent/dock.fixture.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { rowsBody } from "../../shell/projects.fixture.ts";
import { navigate, useRoute } from "../../shell/router.tsx";
import type { Route } from "../../shell/routes.ts";
import { followVisits } from "../../shell/visits.ts";
import { presetsAnswer } from "../../subjects/presets.fixture.ts";
import { fleetBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { RailShells } from "./RailShells.tsx";
import { ShellPage } from "./ShellPage.tsx";
import { NOW, ago, shellBody, shellRead, shellsBody, wireId, wireShell } from "./shells.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
let stop = () => {};
afterEach(() => {
  unmount();
  stop();
  window.history.replaceState(null, "", "/");
});

const ID = wireId("term", 1);

const agent = (n: number): Route => ({ name: "agent", id: wireId("agent", n) });
const shell = (n: number): Route => ({ name: "shell", id: wireId("term", n) });

const done = () => ({ eventIds: [], terminalId: wireId("term", 9) });

/** The page of the shell the address names, as the app draws it. */
function Routed() {
  const route = useRoute();
  return route?.name === "shell" ? createElement(ShellPage, { id: route.id, now: NOW }) : null;
}

/** The page of the shell `ID`, over a client that answers as `answer` says. */
function page(answer: (path: string) => unknown = done, before: readonly Route[] = []) {
  window.history.replaceState(null, "", "/needs-you");
  stop = followVisits();
  for (const route of before) navigate(route);
  if (before.length === 0) window.history.replaceState(null, "", `/shells/${ID}`);
  else navigate({ name: "shell", id: ID });
  const drawn = mount((path) => (path === "/v1/presets" ? presetsAnswer([]) : answer(path)));
  const served = { ...NOTHING_SERVED, app: [{ id: "shell.close", chords: ["mod+w"] }] };
  const routed = createElement(ProjectsProvider, null, createElement(Routed));
  drawn.render(createElement(AppKeysProvider, { served }, routed));
  /** Lists the shells `open`, by number, the agents `agents` and the projects `made`. */
  const others = (
    open: readonly number[],
    agents: readonly number[] = [],
    made: Parameters<typeof rowsBody>[0] = [[1, "larkspur"]],
  ) =>
    act(() => {
      drawn.fake.view(drawn.fake.subOf("shells"), shellsBody(open.map((n) => wireShell(n))));
      drawn.fake.view(drawn.fake.subOf("agents"), fleetBody(agents.map((n) => wireAgent(n))));
      drawn.fake.view(drawn.fake.subOf("work.projects"), rowsBody(made));
    });
  /** Each action posted, with its key. */
  const posts = () =>
    drawn.fake.sent.flatMap((s) => (s.type === "act" ? [`${s.path} ${s.key}`] : []));
  return { ...drawn, posts, others };
}

const text = () => document.body.textContent;
const press = (name: string) =>
  act(async () =>
    [...document.querySelectorAll("button")].find((b) => b.textContent === name)?.click(),
  );

/** Presses the key that closes a shell, and gives what is asked then. */
const keyW = async () => {
  const init = { code: "KeyW", key: "W", ctrlKey: true, shiftKey: true };
  await act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", init)));
  return document.querySelector("[role=alertdialog]")?.getAttribute("aria-label");
};

describe("ShellPage", () => {
  it("draws the shell its address names, and restarts it in the shell it goes to", async () => {
    const { fake } = page();
    act(() => fake.view(1, shellBody(1, { state: "lost", label: "sync log" })));
    const drawn = text();
    await press("Restart");
    expect(drawn).toContain("sync log");
    const acts = fake.sent.filter((s) => s.type === "act");
    expect([[fake.sent[0], ...acts], window.location.pathname]).toEqual([
      [
        expect.objectContaining({ type: "open", view: "shell", args: { id: ID } }),
        expect.objectContaining({ path: `/v1/shells/${ID}/restart`, body: { generation: 3 } }),
      ],
      `/shells/${wireId("term", 9)}`,
    ]);
  });

  it("asks on its key before it ends a program, and closes the shell once told to and leaves", async () => {
    const { fake, posts, others } = page(done, [agent(1)]);
    others([1, 2], [1]);
    const foreground = { command: "vim", since: ago(60) };
    act(() => fake.view(1, shellBody(1, { ...UNSERVED, label: "notes", foreground })));
    const host = document.createElement("div");
    host.className = "terminal-host";
    const input = host.appendChild(document.createElement("textarea"));
    input.className = "xterm-helper-textarea";
    document.querySelector(".shell-well")?.append(host);
    const elsewhere = await keyW();
    input.focus();
    const asked = await keyW();
    const before = posts().length;
    await press("Close it");
    act(() => fake.gone(1, "not_found"));
    expect([elsewhere, asked, before, posts().length, window.location.pathname]).toEqual([
      undefined,
      "vim is still running in notes. Closing the shell stops it.",
      0,
      1,
      `/agents/${wireId("agent", 1)}`,
    ]);
  });

  it("shows a shell it closed as closing while it may still answer", async () => {
    const { fake } = page();
    const opening = { started: false, creatingSince: ago(60), openedAt: ago(60) };
    act(() => fake.view(1, shellBody(1, { state: "creating", ...opening })));
    await press("Force close");
    act(() => fake.view(1, shellBody(1, { state: "closing", ...opening })));
    expect(text()).toContain("Closing…");
  });

  it("stays at a shell closed before they came, saying so, and opens a new one", async () => {
    const { fake, others } = page();
    others([2]);
    act(() => fake.gone(1, "not_found"));
    const said = [
      document.querySelector(".page-message .empty-state-title")?.textContent,
      [...document.querySelectorAll(".page-message :is(a, button)")].map((e) => e.textContent),
      window.location.pathname,
    ];
    await press("New shell");
    expect([said, fake.sent.findLast((s) => s.type === "act"), window.location.pathname]).toEqual([
      ["This shell is closed.", ["New shell"], `/shells/${ID}`],
      expect.objectContaining({ path: "/v1/shells", body: { cwd: "/made/larkspur" } }),
      `/shells/${wireId("term", 9)}`,
    ]);
  });

  it.each<[string, readonly Route[], string]>([
    ["the shell they were at before", [agent(1), shell(3)], `/shells/${wireId("term", 3)}`],
    ["the agent before one that has gone", [agent(1), shell(4)], `/agents/${wireId("agent", 1)}`],
    ["another open shell, with none before", [], `/shells/${wireId("term", 2)}`],
    ["another open shell, from Tasks", [{ name: "tasks" }], `/shells/${wireId("term", 2)}`],
  ])("takes them from a shell that closes under them to %s", (_where, before, to) => {
    const { fake, others } = page(done, before);
    others([1, 2, 3], [1]);
    act(() => fake.view(1, shellBody(1, { state: "lost" })));
    act(() => fake.gone(1, "not_found"));
    expect(window.location.pathname).toBe(to);
  });

  it("stays at a shell that closes under them with nowhere to go, though one opens later", () => {
    const { fake, others } = page(done, [agent(1)]);
    others([1]);
    act(() => fake.view(1, shellBody(1, { state: "lost" })));
    act(() => fake.gone(1, "not_found"));
    others([2]);
    expect([text(), window.location.pathname]).toEqual([
      expect.stringContaining("This shell is closed."),
      `/shells/${ID}`,
    ]);
  });

  it("takes them from the last thing in Bazhen, once it closes under them, to its welcome", () => {
    const { fake, others } = page();
    others([1], [], []);
    act(() => fake.view(1, shellBody(1, { state: "lost" })));
    act(() => fake.gone(1, "not_found"));
    expect(window.location.pathname).toBe("/needs-you");
  });

  it("waits for the shell a restart opens, though the old one goes first", async () => {
    const answer = Promise.withResolvers<unknown>();
    const { fake, others } = page(() => answer.promise);
    others([1, 2]);
    act(() => fake.view(1, shellBody(1, { state: "lost" })));
    await press("Restart");
    act(() => fake.gone(1, "not_found"));
    const before = window.location.pathname;
    await act(async () => answer.resolve(done()));
    expect([before, window.location.pathname]).toEqual([
      `/shells/${ID}`,
      `/shells/${wireId("term", 9)}`,
    ]);
  });

  it("says why a shell can't be shown, and not that it is closed", () => {
    const { fake } = page();
    act(() => fake.gone(1, "unavailable"));
    expect(text()).toContain("Couldn't read the shell: the daemon can't build this view now");
  });

  it("still draws the shell under why it can't be read now", () => {
    const { fake } = page();
    act(() => fake.view(1, shellBody(1, { state: "lost", label: "sync log" })));
    act(() => fake.gone(1, "too_large"));
    const under = [...document.querySelectorAll(".error-state + .shell-well")];
    expect(under.map((e) => e.textContent)).toEqual([expect.stringContaining("sync log")]);
  });

  it("says no shell has an address none could have, and not that one is closed", () => {
    const { fake } = page();
    act(() => fake.gone(1, "bad_args"));
    expect(text()).toContain("No shell has this address.");
  });

  it("keeps the word of a refused dismiss as it goes to the shell Try again opened", async () => {
    const replies = [shellRead(), done(), Promise.reject(new Error("away")), done()];
    const { fake, posts } = page(() => replies.shift());
    act(() => fake.view(1, shellBody(1, { state: "failed", started: false })));
    await press("Try again");
    const said = text();
    await press("Try again");
    const closes = posts().slice(1);
    expect(said).toContain("Dismiss didn't go through for larkspur.");
    expect([window.location.pathname, closes.length, new Set(closes).size]).toEqual([
      `/shells/${wireId("term", 9)}`,
      2,
      1,
    ]);
  });

  it("reads as closing in the rail too, from the same close", async () => {
    const { fake, render } = mount(done);
    const opening = { started: false, openedAt: ago(60) };
    render(
      createElement(
        ProjectsProvider,
        null,
        createElement(RailShells, { now: NOW }),
        createElement(ShellPage, { id: ID, now: NOW }),
      ),
    );
    const list = (state: "creating" | "closing") =>
      shellsBody([wireShell(1, { ...opening, state, creatingSince: ago(60) })]);
    act(() => fake.view(fake.subOf("shells"), list("creating")));
    act(() =>
      fake.view(
        fake.subOf("shell"),
        shellBody(1, { ...opening, state: "creating", creatingSince: ago(60) }),
      ),
    );
    await act(async () =>
      document.querySelector<HTMLButtonElement>(".shell-notice-offers button")?.click(),
    );
    act(() => fake.view(fake.subOf("shells"), list("closing")));
    expect(document.querySelector(".shell-line-open")?.getAttribute("aria-label")).toBe(
      "larkspur, closing",
    );
  });
});
