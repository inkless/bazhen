// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { AppKeysProvider } from "../../shell/keys/AppKeys.tsx";
import { NOTHING_SERVED } from "../../shell/keys/bindings.ts";
import { appKeyHandlers } from "../../shell/keys/listen.ts";
import { EVERY, ProjectsProvider } from "../../shell/project.tsx";
import { rowsBody } from "../../shell/projects.fixture.ts";
import { navigate } from "../../shell/router.tsx";
import type { Route } from "../../shell/routes.ts";
import { presetsAnswer } from "../../subjects/presets.fixture.ts";
import { fleetBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { ShellKeys } from "./ShellKeys.tsx";
import { shellsBody, wireId, wireShell } from "./shells.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

const AGENT: Route = { name: "agent", id: wireId("agent", 1) };
/** The page of an agent the fleet doesn't list. */
const ENDED: Route = { name: "agent", id: wireId("agent", 7) };
const shell = (n: number): Route => ({ name: "shell", id: wireId("term", n) });
const at = (n: number) => `/shells/${wireId("term", n)}`;
const done = () => ({ eventIds: [], terminalId: wireId("term", 9) });

/** Keys for the steps from one shell to the next, which have no default. */
const STEPS = {
  ...NOTHING_SERVED,
  app: [
    { id: "shell.previous", chords: ["mod+alt+arrowleft"] },
    { id: "shell.next", chords: ["mod+alt+arrowright"] },
  ],
};

/**
 * The keys on the page of `route`, in the project larkspur or with all `shown`, over a client that
 * answers as `answer` says. Agent 1 is live in the project fern.
 */
function keysOn(route: Route, answer: () => unknown = done, shown: string = wireId("proj", 1)) {
  navigate(route);
  const page = mount((path) => (path === "/v1/presets" ? presetsAnswer([]) : answer()));
  page.host.stored.set("bazhen.project", shown);
  const handlers = appKeyHandlers(() => undefined);
  const keys = createElement(
    AppKeysProvider,
    { handlers, served: STEPS },
    createElement(ShellKeys),
  );
  page.render(createElement(ProjectsProvider, null, keys));
  act(() => {
    page.fake.view(page.fake.subOf("agents"), fleetBody([wireAgent(1, { project: "fern" })]));
    page.fake.view(
      page.fake.subOf("work.projects"),
      rowsBody([
        [1, "larkspur"],
        [2, "fern"],
      ]),
    );
  });
  const list = (...rows: ReturnType<typeof wireShell>[]) =>
    act(() => page.fake.view(page.fake.subOf("shells"), shellsBody(rows)));
  const asked = () => page.fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));
  return { list, asked };
}

/** Presses `code` with Ctrl and Shift, and Alt too if `alt`; gives whether the app took it, and the path after. */
async function press(code: string, alt = false) {
  const held = { ctrlKey: true, shiftKey: true, altKey: alt };
  const event = new KeyboardEvent("keydown", { code, key: code, ...held, cancelable: true });
  await act(async () => void window.dispatchEvent(event));
  return [event.defaultPrevented, window.location.pathname];
}
const pressT = () => press("KeyT", true);

const OPENED = ["/v1/shells", { cwd: "/made/larkspur" }];

describe("ShellKeys", () => {
  it.each<[string, Route]>([
    ["Tasks", { name: "tasks" }],
    ["a standalone shell", shell(1)],
  ])(
    "opens a standalone shell with either key on the page of %s, and goes to it",
    async (_, on) => {
      const { asked } = keysOn(on);
      const first = await press("Backslash");
      act(() => navigate(on));
      const second = await pressT();
      expect([first, second, asked()]).toEqual([
        [true, at(9)],
        [true, at(9)],
        [OPENED, OPENED],
      ]);
    },
  );

  it("opens a standalone shell from an agent's page with its own key alone", async () => {
    const { asked } = keysOn(ENDED);
    const left = await press("Backslash");
    const before = asked();
    const taken = await pressT();
    expect([left[0], before, taken, asked()]).toEqual([false, [], [true, at(9)], [OPENED]]);
  });

  it("opens one in the open agent's project folder while all projects are shown, and else at home", async () => {
    const { asked } = keysOn(AGENT, done, EVERY.id);
    await pressT();
    act(() => navigate({ name: "tasks" }));
    await pressT();
    expect(asked()).toEqual([
      ["/v1/shells", { cwd: "/made/fern" }],
      ["/v1/shells", {}],
    ]);
  });

  it("opens one shell however fast the keys are pressed", async () => {
    const answer = Promise.withResolvers<unknown>();
    const { asked } = keysOn({ name: "tasks" }, () => answer.promise);
    await pressT();
    await pressT();
    await press("Backslash");
    await act(async () => answer.resolve(done()));
    expect([asked(), window.location.pathname]).toEqual([[OPENED], at(9)]);
  });

  it("steps through the standalone shells in the rail's order, going round, past an agent's", async () => {
    const { list } = keysOn(shell(1));
    const linkedAgentId = wireId("agent", 1);
    // The rail lists them by folder: 1 and 3, then 2.
    list(
      wireShell(1),
      wireShell(4, { linkedAgentId }),
      wireShell(2, { cwd: "/srv" }),
      wireShell(3),
    );
    const paths = [];
    for (const code of ["ArrowRight", "ArrowRight", "ArrowRight", "ArrowLeft"]) {
      paths.push((await press(code, true))[1]);
    }
    expect(paths).toEqual([at(3), at(2), at(1), at(2)]);
  });

  it("leaves the steps to the page with no other shell to go to, and on an agent's shell", async () => {
    const { list } = keysOn(shell(1));
    list(wireShell(1));
    const alone = await press("ArrowRight", true);
    list(wireShell(1, { linkedAgentId: wireId("agent", 1) }), wireShell(2), wireShell(3));
    const agents = await press("ArrowRight", true);
    expect([alone, agents]).toEqual([
      [false, at(1)],
      [false, at(1)],
    ]);
  });
});
