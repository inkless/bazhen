// @vitest-environment happy-dom
import type { StartPhase } from "@bazhen/protocol/web";
import { act, createElement, useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { wireCard, wireId } from "../agent/agent.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { type Groups, projectsBody } from "../../shell/projects.fixture.ts";
import { shellBody, shellsBody, wireShell } from "../shells/shells.fixture.ts";
import { StartAgent } from "./StartAgent.tsx";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const ID = wireId("agent", 4);
const STARTED = { agentId: ID, terminalId: null, eventIds: [] };

const refused = (code: string | null, message: string) =>
  Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));

/** The dialog, open, and a button that opens it again. */
function Page() {
  const [isOpen, setOpen] = useState(true);
  const again = createElement("button", { type: "button", onClick: () => setOpen(true) }, "Again");
  const dialog = createElement(StartAgent, {
    isOpen,
    onOpenChange: setOpen,
    onStarted: (go) => {
      setOpen(false);
      go();
    },
  });
  return createElement(ProjectsProvider, null, again, dialog);
}

const noAnswer = () => refused("invalid_request", "");

const roleOf = (key: string, title: string) => ({
  key,
  title,
  description: `What a ${key} does.`,
  grants: [],
  singlePerTask: false,
  maxActiveTasks: null,
  prompt: "",
  source: "builtin",
});
const ROLES = {
  roles: [roleOf("lead", "Lead"), roleOf("worker", "Worker")],
  problems: [],
  notices: [],
};

const LAUNCH = /^\/v1\/(?:roles\/[^/]+\/)?agents$/;

/**
 * Draws the page; each launch is answered by `reply`, the roles by `roles`, and all else by
 * `others`, given its path.
 */
function open(
  reply: () => unknown,
  others: (path: string) => unknown = noAnswer,
  roles: () => unknown = () => ROLES,
) {
  window.history.replaceState(null, "", "/needs-you");
  const answer = (path: string) => {
    if (LAUNCH.test(path)) return reply();
    return path === "/v1/roles" ? roles() : others(path);
  };
  const page = mount(answer);
  page.render(createElement(Page));
  const launches = () =>
    page.fake.sent.flatMap((s) => (s.type === "act" && LAUNCH.test(s.path) ? [s] : []));
  return { launches, fake: page.fake };
}

/** The path of a view it read once. */
const viewRead = (s: ReturnType<typeof open>["fake"]["sent"][number]) =>
  s.type === "get" && s.path !== "/v1/roles" ? [s.path] : [];

const field = (label: string) =>
  [...document.querySelectorAll("label")]
    .find((l) => l.textContent?.startsWith(label))
    ?.querySelector("input");

/** Types `text` in the field `label` names, as React hears it. */
const type = (label: string, text: string) =>
  act(() => {
    const input = field(label);
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(HTMLInputElement.prototype, "value", text, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });

const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) =>
    b.textContent?.startsWith(label),
  );

/** Presses `label`'s button and lets what it asked settle. */
const press = (label: string) =>
  act(async () => {
    button(label)?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

const alerts = () =>
  [...document.querySelectorAll('.start-agent [role="alert"]')].map((e) => e.textContent);
/** Whether the field `label` names is marked wrong, and the words that describe it. */
const wrong = (label: string) => {
  const input = field(label);
  const by = input?.getAttribute("aria-describedby");
  return [
    input?.getAttribute("aria-invalid"),
    by == null ? null : document.getElementById(by)?.textContent,
  ];
};
const dialogs = () => document.querySelectorAll("[role=dialog]").length;

/** Shell `n`, opened in `cwd` after those of a lower number, and agent `agent`'s if one is given. */
const at = (n: number, cwd: string, agent?: number) =>
  wireShell(n, {
    cwd,
    openedAt: `2026-12-20T10:0${n}:00Z`,
    linkedAgentId: agent === undefined ? null : wireId("agent", agent),
  });

/** Answers the fleet's view with the live agents of `groups`. */
function fleet(fake: ReturnType<typeof open>["fake"], groups: Groups) {
  const asked = fake.sent.filter((s) => s.type === "open").filter((s) => s.view === "agents");
  for (const { sub } of asked) act(() => fake.view(sub, projectsBody(groups)));
}

/**
 * Answers the fleet's view with one Codex agent starting in lark, its start in `startPhase`, and
 * the live agents of `others`.
 */
function codexStarts(
  fake: ReturnType<typeof open>["fake"],
  startPhase: StartPhase | null,
  others: Groups = [],
) {
  const { fields, lists } = projectsBody([["lark", [1]], ...others]);
  const starting = { harness: "codex", state: "starting", startPhase };
  const agents = (lists["agents"] ?? []).map((row, i) => (i === 0 ? { ...row, ...starting } : row));
  const asked = fake.sent.filter((s) => s.type === "open").filter((s) => s.view === "agents");
  for (const { sub } of asked) act(() => fake.view(sub, { fields, lists: { ...lists, agents } }));
}

/** What the dialog says its start waits on. */
const waitsOn = () => document.querySelector('.start-agent-wait[role="status"]')?.textContent;

/** What the agent whose view is at `path` says of its project, each agent in a folder of its own. */
const cardAt = (project: string) => (path: string) => card(project, `/src/${path.slice(-1)}`);

const card = (project: string, cwd = "/src/lark") => ({
  at: 1,
  body: { fields: {}, lists: { agent: [wireCard({ project, cwd })] } },
});

const projectRows = () => [
  ...document.querySelectorAll<HTMLButtonElement>(".start-agent-projects li > button"),
];

/** Chooses the project whose row starts with `name`. */
async function choose(name: string) {
  await press("Project: ");
  await act(async () => {
    projectRows()
      .find((row) => row.textContent.startsWith(name))
      ?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

const roles = () => [...document.querySelectorAll<HTMLInputElement>(".start-agent-role input")];
const role = () => roles().find((input) => input.checked)?.value;
const pickRole = (key: string) =>
  act(() =>
    roles()
      .find((input) => input.value === key)
      ?.click(),
  );

/** Lays the role list out, `height` tall over rows of 50px; `resize` changes that and says so. */
function layRoles(height: number) {
  const size = { height };
  const watched = new Map<Element, () => void>();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly #seen: () => void;
      readonly #mine = new Set<Element>();
      constructor(seen: () => void) {
        this.#seen = seen;
      }
      observe(element: Element) {
        if (!element.matches(".start-agent-role-list")) return;
        this.#mine.add(element);
        watched.set(element, this.#seen);
        this.#seen();
      }
      disconnect() {
        for (const element of this.#mine) watched.delete(element);
      }
    },
  );
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    if (this.matches(".start-agent-role-list")) return new DOMRect(0, 0, 500, size.height);
    const row = [...document.querySelectorAll(".start-agent-role")].indexOf(this);
    return new DOMRect(0, row * 50 - (this.parentElement?.scrollTop ?? 0), 500, 50);
  });
  return {
    resize: (to: number) => {
      size.height = to;
      for (const seen of watched.values()) seen();
    },
    scrolled: () => document.querySelector(".start-agent-role-list")?.scrollTop,
  };
}

/** Answers the shells view with `rows`. */
function list(fake: ReturnType<typeof open>["fake"], ...rows: ReturnType<typeof at>[]) {
  const asked = fake.sent.filter((s) => s.type === "open").filter((s) => s.view === "shells");
  for (const { sub } of asked) act(() => fake.view(sub, shellsBody(rows)));
}

const recent = () =>
  [...document.querySelectorAll('[role="group"] button')].map((b) => b.textContent);

/** Draws the page, whose reads of a shell wait until each is answered, by its shell's number. */
function openReads() {
  const waiting = new Map<string, PromiseWithResolvers<unknown>>();
  const { fake } = open(
    () => STARTED,
    (path) => {
      const read = Promise.withResolvers<unknown>();
      waiting.set(path, read);
      return read.promise;
    },
  );
  const settle = (n: number, how: (read: PromiseWithResolvers<unknown>) => void) =>
    act(async () => {
      const read = waiting.get(`/v1/views/shell?id=${wireId("term", n)}`);
      expect(read).toBeDefined();
      if (read !== undefined) how(read);
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  const reads = {
    answer: (n: number, cwd: string) =>
      settle(n, (read) => read.resolve({ at: 1, body: shellBody(n, { cwd }) })),
    fail: (n: number, message: string) =>
      settle(n, (read) =>
        read.reject(Object.assign(new Error(message), { problem: { code: "not_found", message } })),
      ),
  };
  return { fake, reads };
}

describe("StartAgent", () => {
  it("can't start until there is a directory", () => {
    open(() => STARTED);
    const before = button("Start")?.disabled;
    type("Directory", "~/src/lark");
    expect([before, button("Start")?.disabled]).toEqual([true, false]);
  });

  it("starts what was chosen, with no name when none was typed", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", " ~/src/lark ");
    await act(async () =>
      document.querySelector<HTMLInputElement>('input[type="radio"][value="codex"]')?.click(),
    );
    await press("Start");
    expect(launches().map((l) => l.body)).toEqual([{ harness: "codex", cwd: "~/src/lark" }]);
  });

  it("closes once started, says so, and opens the new agent's page", async () => {
    open(() => STARTED);
    type("Directory", "~/src/lark");
    type("Name", "wren");
    await press("Start");
    expect([
      dialogs(),
      document.querySelector(".toast")?.textContent,
      window.location.pathname,
    ]).toEqual([0, expect.stringContaining("Started wren."), `/agents/${ID}`]);
  });

  it("says the name the daemon gave an agent started with none", async () => {
    const body = { fields: {}, lists: { agent: [wireCard({ id: ID, name: "lark-4" })] } };
    const { fake } = open(
      () => STARTED,
      () => ({ at: 1, body }),
    );
    type("Directory", "~/src/lark");
    await press("Start");
    expect([fake.sent.flatMap(viewRead), document.querySelector(".toast")?.textContent]).toEqual([
      [`/v1/views/agent?id=${ID}`],
      expect.stringContaining("Started lark-4."),
    ]);
  });

  it("says why a start was refused, and keeps what was typed", async () => {
    open(() => refused("invalid_request", "~/src/lrk does not exist"));
    type("Directory", "~/src/lrk");
    type("Name", "wren");
    await press("Start");
    expect([alerts(), field("Directory")?.value, field("Name")?.value]).toEqual([
      ["~/src/lrk does not exist"],
      "~/src/lrk",
      "wren",
    ]);
  });

  it("gives an unanswered start the same key when tried again unchanged", async () => {
    const { launches } = open(() => refused(null, "couldn't reach the daemon"));
    type("Directory", "~/src/lark");
    await press("Start");
    await press("Start");
    const [first, second] = launches();
    expect([launches().length, second?.key]).toEqual([2, first?.key]);
  });

  it("gives a start changed since, or one refused, a key of its own", async () => {
    const answers = [
      refused(null, "couldn't reach the daemon"),
      refused("launch_failed", "claude isn't installed"),
      refused("launch_failed", "claude isn't installed"),
    ];
    for (const answer of answers) answer.catch(() => undefined);
    const { launches } = open(() => answers.shift());
    type("Directory", "~/src/lark");
    await press("Start");
    type("Directory", "~/src/wren");
    await press("Start");
    await press("Start");
    expect(new Set(launches().map((l) => l.key)).size).toBe(3);
  });

  it("asks nothing for a name no agent can have, and says why", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", "~/src/lark");
    type("Name", "two words");
    await press("Start");
    expect([launches().length, alerts()]).toEqual([0, [expect.stringContaining("a name is")]]);
  });

  it("says a pending start waits on its harness's install, for as long as it runs", async () => {
    const { fake } = open(() => new Promise(() => undefined));
    codexStarts(fake, "installing");
    type("Directory", "~/src/lark");
    await act(async () =>
      document.querySelector<HTMLInputElement>('input[type="radio"][value="codex"]')?.click(),
    );
    const before = waitsOn();
    await press("Start");
    const during = waitsOn();
    codexStarts(fake, null);
    expect([before, during, waitsOn()]).toEqual([
      "",
      "Codex is installing first. That happens once, and can take a few minutes.",
      "",
    ]);
  });

  it("says a start in one project waits on its harness's install for another's agent", async () => {
    const { fake } = open(() => new Promise(() => undefined), cardAt("fern"));
    codexStarts(fake, "installing", [["fern", [2]]]);
    await choose("fern");
    await act(async () =>
      document.querySelector<HTMLInputElement>('input[type="radio"][value="codex"]')?.click(),
    );
    await press("Start");
    expect(waitsOn()).toContain("Codex is installing first.");
  });

  it("says nothing of an install by another harness than the one it starts", async () => {
    const { fake } = open(() => new Promise(() => undefined));
    codexStarts(fake, "installing");
    type("Directory", "~/src/lark");
    await press("Start");
    expect(waitsOn()).toBe("");
  });

  it("stays open under Escape while a start is on its way", async () => {
    open(() => new Promise(() => undefined));
    type("Directory", "~/src/lark");
    await press("Start");
    await act(async () => {
      const init = { key: "Escape", bubbles: true, cancelable: true };
      document.querySelector("[role=dialog]")?.dispatchEvent(new KeyboardEvent("keydown", init));
    });
    expect(dialogs()).toBe(1);
  });

  it("marks the field a refusal is about, and says why with it", async () => {
    const answers = [
      refused("invalid_request", "~/src/lrk does not exist"),
      refused("conflict", "another agent is named wren"),
      refused("launch_failed", "claude isn't installed"),
    ];
    for (const answer of answers) answer.catch(() => undefined);
    open(() => answers.shift());
    type("Directory", "~/src/lrk");
    type("Name", "wren");
    const seen = [];
    for (let i = 0; i < 3; i++) {
      await press("Start");
      seen.push([wrong("Directory"), wrong("Name")]);
    }
    const fine = ["false", null];
    expect(seen).toEqual([
      [["true", "~/src/lrk does not exist"], fine],
      [fine, ["true", "another agent is named wren"]],
      [fine, fine],
    ]);
  });

  it("offers the folders of the shells opened last, and takes the whole of the one pressed", async () => {
    const whole = "/src/d/whose/rest/the/list/cut";
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"), at(2, "/src/b"), at(3, "/src/c"), at(4, "/src/d"), at(5, "/src/c"));
    const offered = recent();
    await press("/src/d");
    await reads.answer(4, whole);
    expect([offered, field("Directory")?.value]).toEqual([["/src/c", "/src/d", "/src/b"], whole]);
  });

  it("offers two folders the list may have cut alike as two", () => {
    const { fake } = openReads();
    const cut = `/src/${"long/".repeat(39)}`;
    list(fake, at(1, cut), at(2, cut));
    expect(recent()).toEqual([cut, cut]);
  });

  it("drops the read of an older press that answers after the newer one", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"), at(2, "/src/b"));
    await press("/src/a");
    await press("/src/b");
    await reads.answer(2, "/src/b");
    await reads.answer(1, "/src/a");
    expect(field("Directory")?.value).toBe("/src/b");
  });

  it("drops the read of an older press that answers before the newer one", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"), at(2, "/src/b"));
    await press("/src/a");
    await press("/src/b");
    await reads.answer(1, "/src/a");
    const between = [field("Directory")?.value, button("Start")?.disabled];
    await reads.answer(2, "/src/b");
    expect([between, field("Directory")?.value]).toEqual([["", true], "/src/b"]);
  });

  it("says nothing of a dropped read that fails late", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"), at(2, "/src/b"));
    await press("/src/a");
    await press("/src/b");
    await reads.answer(2, "/src/b");
    await reads.fail(1, "no such shell");
    expect([alerts(), field("Directory")?.value]).toEqual([[], "/src/b"]);
  });

  it("keeps a directory typed while a folder is read", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"));
    await press("/src/a");
    type("Directory", "~/typed");
    await reads.answer(1, "/src/a");
    expect(field("Directory")?.value).toBe("~/typed");
  });

  it("can't start while a folder is read", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"));
    type("Directory", "~/typed");
    await press("/src/a");
    const during = button("Start")?.disabled;
    await reads.answer(1, "/src/a");
    expect([during, button("Start")?.disabled]).toEqual([true, false]);
  });

  it("says why a folder can't be had, and leaves Directory as it was, not marked wrong", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"));
    type("Directory", "~/typed");
    await press("/src/a");
    await reads.fail(1, "no such shell");
    expect([alerts(), field("Directory")?.value, wrong("Directory")]).toEqual([
      [expect.stringContaining("no such shell")],
      "~/typed",
      ["false", null],
    ]);
  });

  it("keeps the chosen role in view as the role list shrinks and as another is chosen", async () => {
    const { resize, scrolled } = layRoles(150);
    open(() => STARTED);
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    const whole = scrolled();
    resize(100);
    const shrunk = scrolled();
    pickRole("worker");
    const shown = scrolled();
    pickRole("lead");
    expect({ whole, shrunk, shown, up: scrolled() }).toEqual({
      whole: 0,
      shrunk: 50,
      shown: 50,
      up: 0,
    });
  });

  it("starts in the project chosen, by its whole name, as a Worker", async () => {
    const { fake, launches } = open(() => STARTED, cardAt("lark, whole"));
    fleet(fake, [["lark", [1, 2]]]);
    await choose("lark");
    type("Directory", "~/src/lark");
    await press("Start");
    expect(launches().map((l) => [l.path, l.body])).toEqual([
      [
        "/v1/roles/worker/agents",
        { harness: "claude-code", cwd: "~/src/lark", project: "lark, whole" },
      ],
    ]);
  });

  it("starts in the folder a project's agents share, asking for none", async () => {
    const { fake, launches } = open(
      () => STARTED,
      () => card("lark", "/src/shared"),
    );
    fleet(fake, [["lark", [1, 2]]]);
    await choose("lark");
    const shown = [document.querySelector(".start-agent-where p")?.textContent, field("Directory")];
    await press("Start");
    expect([shown, launches().map((l) => l.body)]).toEqual([
      ["Starts in /src/shared", undefined],
      [expect.objectContaining({ cwd: "/src/shared", project: "lark" })],
    ]);
  });

  it("asks for a directory when not every agent of the project can be read", async () => {
    const reads = [() => refused("not_found", "no such agent"), () => card("lark, whole")];
    const { fake, launches } = open(
      () => STARTED,
      () => reads.shift()?.(),
    );
    fleet(fake, [["lark", [1, 2]]]);
    await choose("lark");
    expect(field("Directory")).toBeDefined();
    type("Directory", "/src/typed");
    await press("Start");
    expect([alerts(), launches().map((l) => l.body)]).toEqual([
      [],
      [expect.objectContaining({ cwd: "/src/typed", project: "lark, whole" })],
    ]);
  });

  it("lets the person change the folder a project's agents share", async () => {
    const { fake, launches } = open(
      () => STARTED,
      () => card("lark", "/src/shared"),
    );
    fleet(fake, [["lark", [1]]]);
    await choose("lark");
    await press("Change");
    const given = [field("Directory")?.value, document.activeElement === field("Directory")];
    expect(field("Directory")).toBeDefined();
    type("Directory", "/src/other");
    await press("Start");
    expect([given, launches().map((l) => l.body)]).toEqual([
      ["/src/shared", true],
      [expect.objectContaining({ cwd: "/src/other", project: "lark" })],
    ]);
  });

  it("says a start in a role was refused of the start, not of Directory", async () => {
    open(() => refused("invalid_request", "no role is defined as lead"));
    await press("Solo");
    pickRole("lead");
    type("Directory", "~/src/lark");
    await press("Start");
    expect([alerts(), wrong("Directory")]).toEqual([
      ["no role is defined as lead"],
      ["false", null],
    ]);
  });

  it("offers every role to an agent of no project, and starts it in the one picked", async () => {
    const { launches } = open(() => STARTED);
    await press("Solo");
    const offered = roles().map((input) => [input.value, input.disabled]);
    pickRole("lead");
    type("Directory", "~/src/lark");
    await press("Start");
    expect([offered, launches().map((l) => [l.path, l.body])]).toEqual([
      [
        ["lead", false],
        ["worker", false],
        ["", false],
      ],
      [["/v1/roles/lead/agents", { harness: "claude-code", cwd: "~/src/lark" }]],
    ]);
  });

  it("goes back to a project's own role, or Solo's, until the person picks one", async () => {
    const { fake } = open(
      () => STARTED,
      () => card("lark"),
    );
    await press("Solo");
    fleet(fake, [["lark", [1]]]);
    const seen = [role()];
    await choose("lark");
    seen.push(role());
    await choose("Solo");
    seen.push(role());
    pickRole("lead");
    await choose("lark");
    seen.push(role());
    expect(seen).toEqual(["", "worker", "", "lead"]);
  });

  it("says why the roles can't be read, and still starts an agent of none", async () => {
    const { launches } = open(
      () => STARTED,
      noAnswer,
      () => refused("internal", "no config folder"),
    );
    await press("Solo");
    const said = [alerts(), roles().length];
    type("Directory", "~/src/lark");
    await press("Start");
    expect([...said, launches().map((l) => l.path)]).toEqual([
      [expect.stringContaining("no config folder")],
      1,
      ["/v1/agents"],
    ]);
  });

  it("can't start in a project until the roles are read", async () => {
    const { fake } = open(
      () => STARTED,
      () => card("lark"),
      () => new Promise(() => undefined),
    );
    fleet(fake, [["lark", [1]]]);
    type("Directory", "~/src/lark");
    const solo = button("Start")?.disabled;
    await choose("lark");
    expect([solo, button("Start")?.disabled]).toEqual([false, true]);
  });

  it("can't start in a project whose name can't be read whole, and says why", async () => {
    const answers = [() => card("l".repeat(1024)), () => refused("not_found", "no such agent")];
    const seen = [];
    for (const answer of answers) {
      const { fake } = open(() => STARTED, answer);
      fleet(fake, [["lark", [1]]]);
      type("Directory", "~/src/lark");
      await choose("lark");
      seen.push([alerts(), button("Start")?.disabled]);
      unmount();
    }
    expect(seen).toEqual([
      [[expect.stringContaining("too long")], true],
      [[expect.stringContaining("no such agent")], true],
    ]);
  });

  it("starts in the project chosen last, though an earlier one's name comes later", async () => {
    const first = Promise.withResolvers<unknown>();
    const names = [first.promise, card("fern")];
    const { fake, launches } = open(
      () => STARTED,
      () => names.shift(),
    );
    fleet(fake, [
      ["lark", [1]],
      ["fern", [2]],
    ]);
    await choose("lark");
    await choose("fern");
    await act(async () => first.resolve(card("lark")));
    await press("Start");
    expect(launches().map((l) => l.body)).toEqual([expect.objectContaining({ project: "fern" })]);
  });

  it("leaves out agents of no name's project, and says why one with none live is off", async () => {
    const { fake } = open(() => STARTED);
    fleet(fake, [
      ["lark", [1]],
      ["", [2]],
    ]);
    fleet(fake, [
      ["", [2]],
      ["fern", [3]],
    ]);
    await press("Project: ");
    const offered = projectRows().map((row) => [
      row.textContent.trim(),
      row.getAttribute("aria-disabled"),
    ]);
    expect(offered).toEqual([
      ["Solo No project: pick a directory", null],
      ["fern 1 agent running", null],
      [expect.stringMatching(/^lark No live agent/), "true"],
    ]);
  });

  it("offers a project the folders of its own agents alone", async () => {
    const { fake } = open(() => STARTED, cardAt("lark"));
    fleet(fake, [["lark", [1, 2]]]);
    list(fake, at(1, "/src/lark", 1), at(2, "/src/other", 3), at(3, "/src/mine"));
    const solo = recent();
    await choose("lark");
    expect([solo, recent()]).toEqual([["/src/mine", "/src/other", "/src/lark"], ["/src/lark"]]);
  });

  it("starts from an empty form each time it opens", async () => {
    open(() => STARTED);
    type("Directory", "~/src/lark");
    await press("Cancel");
    const closed = dialogs();
    await press("Again");
    expect([closed, field("Directory")?.value]).toEqual([0, ""]);
  });
});
