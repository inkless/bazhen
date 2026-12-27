// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { ProjectsProvider } from "../../shell/project.tsx";
import { HOME, type Listed, rowsBody } from "../../shell/projects.fixture.ts";
import { navigate } from "../../shell/router.tsx";
import { mounted } from "../needs-you/needs.fixture.ts";
import { keepLastRoom } from "../../terminal/last-room.ts";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { RailShells } from "./RailShells.tsx";
import {
  NOW,
  shellRead,
  shellsBody as body,
  usedBody,
  wireId,
  wireShell as wire,
} from "./shells.fixture.ts";
import { presetsAnswer } from "../../subjects/presets.fixture.ts";
import { fleetBody } from "../fleet/fleet.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

const done = () => ({ eventIds: [], terminalId: wireId("term", 9) });
const refused = (code: string, message: string) =>
  Promise.reject(Object.assign(new Error("no"), { problem: { code, message } }));

/** Types `folder` in the dialog's field. */
const typeFolder = (folder: string) =>
  act(async () => {
    const input = document.querySelector<HTMLInputElement>("[role=dialog] input");
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(HTMLInputElement.prototype, "value", folder, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });
const submit = () =>
  act(async () => document.querySelector<HTMLFormElement>("[role=dialog] form")?.requestSubmit());

const items = () => [...document.querySelectorAll<HTMLElement>("[role=menuitem]")];
/** Picks the menu's item called `label`. */
const pick = (label: string) =>
  act(async () =>
    items()
      .find((item) => item.querySelector(".menu-item-label")?.textContent === label)
      ?.click(),
  );

function rail(answer: (path: string) => unknown = done) {
  const page = mount((path) => (path === "/v1/presets" ? presetsAnswer([]) : answer(path)));
  const streams = fakeStreams({ screen: "" });
  page.render(
    createElement(
      StreamsContext,
      { value: streams },
      createElement(ProjectsProvider, null, createElement(RailShells, { now: NOW })),
    ),
  );
  /** What was asked of `view`, each time it was opened. */
  const opens = (view: string) =>
    page.fake.sent.flatMap((s) => (s.type === "open" && s.view === view ? [s] : []));
  const list = (...of: Parameters<typeof body>) =>
    act(() => page.fake.view(page.fake.subOf("shells"), body(...of)));
  /** Lists `projects`, the first of them current, and the folders of `used`. */
  const know = (projects: readonly Listed[], used: readonly string[] = []) =>
    act(() => {
      page.fake.view(page.fake.subOf("agents"), fleetBody([]));
      page.fake.view(page.fake.subOf("work.projects"), rowsBody(projects));
      page.fake.view(page.fake.subOf("recent_folders"), usedBody(used));
    });
  const press = (label: string) =>
    act(async () => {
      [...page.element.querySelectorAll("button")].find((b) => b.textContent === label)?.click();
    });
  const names = () =>
    [...page.element.querySelectorAll(".shell-line-open")].map((e) => e.getAttribute("aria-label"));
  const posts = () => page.fake.sent.filter((s) => s.type === "act");
  /** The body of each shell asked for. */
  const asked = () => posts().flatMap((s) => (s.path === "/v1/shells" ? [s.body] : []));
  const click = (label: string) =>
    act(async () =>
      page.element.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`)?.click(),
    );
  /** Opens the arrow's menu, and gives what each item says. */
  const menu = async () => {
    await click("Open a shell in another folder");
    return items().map((item) =>
      [...item.querySelectorAll(".menu-item-text > *")].map((e) => e.textContent).join(" · "),
    );
  };
  return { ...page, streams, press, click, menu, names, posts, asked, opens, list, know };
}

describe("RailShells", () => {
  it("lists the shells it can read, leaving out one it can't", () => {
    const { list, names } = rail();
    const odd = { ...wire(2), state: "shimmer" };
    list([wire(1, { label: "api" }), odd]);
    expect(names()).toEqual(["api, idle"]);
  });

  it("says why the shells can't be read, in place of a list", () => {
    const { fake, element } = rail();
    act(() => fake.gone(fake.subOf("shells"), "unavailable"));
    expect([
      element.querySelector("[role=alert]")?.textContent,
      element.querySelector(".shell-list"),
    ]).toEqual(["Couldn't read the shells: the daemon can't build this view now", null]);
  });

  it("asks for more on Show more, keeping the list drawn meanwhile", async () => {
    const { list, opens, names, press } = rail();
    list([wire(1)], 150);
    await press("Show more");
    expect([opens("shells")[1]?.args, names()]).toEqual([{ shown: 200 }, ["larkspur, idle"]]);
  });

  it("opens one shell however fast New shell is pressed, and goes to it", async () => {
    const opened = Promise.withResolvers<unknown>();
    const { list, press, posts } = rail(() => opened.promise);
    list([]);
    await press("New shell");
    await press("New shell");
    await act(async () => opened.resolve({ eventIds: [], terminalId: wireId("term", 9) }));
    expect([posts().map((s) => s.path), window.location.pathname]).toEqual([
      ["/v1/shells"],
      `/shells/${wireId("term", 9)}`,
    ]);
  });

  it("opens a shell at the room the page last gave a terminal, new or tried again", async () => {
    const opened = { eventIds: [], terminalId: wireId("term", 9) };
    const replies = [opened, opened, shellRead({ cwd: "/srv" }), opened, opened];
    const { list, press, posts, streams } = rail(() => replies.shift());
    list([wire(1, { state: "failed", cwd: "/srv" })]);
    await press("New shell");
    keepLastRoom(streams, { cols: 132, rows: 43 });
    await press("New shell");
    await press("Try again");
    const opens = posts().filter((s) => s.path === "/v1/shells");
    expect(opens.map((s) => s.body)).toEqual([
      {},
      { cols: 132, rows: 43 },
      { cwd: "/srv", cols: 132, rows: 43 },
    ]);
  });

  it("tries a failed shell again in its whole folder, not its row's cut one", async () => {
    const whole = `/srv/${"deep/".repeat(60)}larkspur`;
    const opened = { eventIds: [], terminalId: wireId("term", 9) };
    const replies = [shellRead({ cwd: whole }), opened, opened];
    const { list, press, posts } = rail(() => replies.shift());
    list([wire(1, { state: "failed", cwd: whole.slice(0, 200) })]);
    await press("Try again");
    expect(posts()[0]?.body).toEqual({ cwd: whole });
  });

  it("says why no shell was opened, and lets it be asked again", async () => {
    const refusal = Object.assign(new Error("no"), {
      problem: { message: "All start slots are held." },
    });
    const { list, press, posts } = rail(() => Promise.reject(refusal));
    list([]);
    await press("New shell");
    const said = document.querySelector(".toast [role=alert]")?.textContent;
    await press("New shell");
    expect([said?.includes("All start slots are held."), posts().length]).toEqual([true, 2]);
  });

  it("leaves the person where they have gone while a new shell was opening", async () => {
    const reply = Promise.withResolvers<unknown>();
    const { list, press, posts } = rail(() => reply.promise);
    list([]);
    await press("New shell");
    act(() => navigate({ name: "tasks" }));
    await act(async () => reply.resolve({ eventIds: [], terminalId: wireId("term", 9) }));
    expect([posts().length, window.location.pathname]).toEqual([1, "/tasks"]);
  });

  it.each<[string, readonly Listed[], string, object]>([
    [
      "in the current project's folder",
      [[1, "larkspur"], "none"],
      "New shell in /made/larkspur",
      { cwd: "/made/larkspur" },
    ],
    ["at home for No project", ["none", [1, "larkspur"]], "New shell in your home folder", {}],
  ])("opens a shell %s, saying so", async (_where, projects, name, how) => {
    const { list, know, press, asked, element } = rail();
    list([]);
    know(projects);
    const said = element.querySelector(".shell-list-new button")?.getAttribute("aria-label");
    await press("New shell");
    expect([said, asked()]).toEqual([name, [how]]);
  });

  it("tells a screen reader the key that opens a standalone shell, at New shell", () => {
    const { list, element } = rail();
    list([]);
    const button = element.querySelector(".shell-list-new button");
    const described = document.getElementById(String(button?.getAttribute("aria-describedby")));
    expect(described?.textContent).toBe("Control Alt Shift T");
  });

  it("opens one more in a folder's own, whole, not its row's cut one", async () => {
    const whole = `/srv/${"deep/".repeat(60)}larkspur`;
    const replies = [shellRead({ cwd: whole, state: "running" }), done()];
    const { list, click, asked } = rail(() => replies.shift());
    list([wire(1, { cwd: "/srv/deep" })]);
    await click("Open another shell in /srv/deep");
    expect(asked()).toEqual([{ cwd: whole }]);
  });

  it("lists the other places a shell can open, each once", async () => {
    const { list, know, menu } = rail();
    list([]);
    know([[1, "larkspur"], [2, "wren"], "none"], ["/made/wren", "/srv", "/made/larkspur", HOME]);
    expect(await menu()).toEqual(["wren · /made/wren", "/srv", "Home folder", "Other folder…"]);
  });

  it.each([
    ["wren", { cwd: "/made/wren" }],
    ["/srv", { cwd: "/srv" }],
    ["Home folder", {}],
  ])("opens a shell where the menu's %s says", async (item, how) => {
    const { list, know, menu, asked } = rail();
    list([]);
    know(
      [
        [1, "larkspur"],
        [2, "wren"],
      ],
      ["/srv"],
    );
    await menu();
    await pick(item);
    expect([asked(), window.location.pathname]).toEqual([[how], `/shells/${wireId("term", 9)}`]);
  });

  it("asks for the folder of Other folder…, and opens the shell there", async () => {
    const { list, menu, asked } = rail();
    list([]);
    await menu();
    await pick("Other folder…");
    await typeFolder(" ~/src/wren ");
    await submit();
    expect([asked(), window.location.pathname, document.querySelector("[role=dialog]")]).toEqual([
      [{ cwd: "~/src/wren" }],
      `/shells/${wireId("term", 9)}`,
      null,
    ]);
  });

  it("says at the field why the typed folder was refused, and keeps it there to change", async () => {
    const why = "/nowhere does not exist";
    const { list, menu } = rail(() => refused("invalid_request", why));
    list([]);
    await menu();
    await pick("Other folder…");
    await typeFolder("/nowhere");
    await submit();
    const input = document.querySelector<HTMLInputElement>("[role=dialog] input");
    const said = document.querySelector(`[role=dialog] [role=alert]`);
    expect([input?.value, said?.textContent, input?.getAttribute("aria-describedby")]).toEqual([
      "/nowhere",
      why,
      said?.id,
    ]);
    expect(document.querySelector(".toast")).toBeNull();
  });
});
