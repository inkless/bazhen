import {
  type Arbitrary,
  array,
  constant,
  constantFrom,
  oneof,
  sample,
  string,
  tuple,
} from "fast-check";
import { describe, expect, it } from "vitest";
import { HOME, parseRoute, pathOf, type Route } from "./routes.ts";

const isName = (name: string) => name !== "." && name !== ".." && !name.includes("/");

const anyRoute: Arbitrary<Route> = oneof(
  constant<Route>({ name: "needs-you" }),
  constant<Route>({ name: "tasks" }),
  constant<Route>({ name: "settings" }),
  constant<Route>({ name: "settings", at: "plugins" }),
  constant<Route>({ name: "spending" }),
  tuple(
    constantFrom("agent", "shell", "task"),
    string({ minLength: 1 }).filter((id) => id !== "." && id !== ".."),
  ).map(([name, id]): Route => ({ name, id })),
  tuple(
    string({ minLength: 1 }).filter(isName),
    array(string({ minLength: 1 }).filter(isName), { minLength: 1, maxLength: 4 }),
  ).map(([id, names]): Route => ({ name: "task-file", id, path: names.join("/") })),
  tuple(
    string({ minLength: 1 }).filter(isName),
    array(string({ minLength: 1 }).filter(isName), { minLength: 1, maxLength: 5 }),
  ).map(([id, names]): Route => ({ name: "agent", id, file: names.join("/") })),
  array(string({ minLength: 1 }).filter(isName), { minLength: 1, maxLength: 5 }).map(
    (names): Route => ({ name: "notebook-file", path: names.join("/") }),
  ),
  array(string({ minLength: 1 }).filter(isName), { minLength: 1, maxLength: 5 }).map(
    (names): Route => ({ name: "notebook-folder", path: names.join("/") }),
  ),
  string({ minLength: 1 })
    .filter(isName)
    .map((id): Route => ({ name: "task", id, at: "files" })),
  constant<Route>({ name: "presets" }),
  constant<Route>({ name: "presets", show: { of: "text" } }),
  constant<Route>({ name: "presets", show: { of: "minimal" } }),
  constant<Route>({ name: "presets", show: { of: "own" } }),
  constant<Route>({ name: "presets", show: { of: "reminders" } }),
  string({ minLength: 1 })
    .filter(isName)
    .map((id): Route => ({ name: "presets", show: { of: "agent", id } })),
  string({ minLength: 1 })
    .filter(isName)
    .map((name): Route => ({ name: "presets", show: { of: "skill", name } })),
  tuple(constantFrom("preset", "tools"), string({ minLength: 1 }).filter(isName)).map(
    ([of, id]): Route => ({
      name: "presets",
      show: of === "preset" ? { of, key: id } : { of: "tools", harness: id },
    }),
  ),
);

/** The route of the file whose path, as sent, is `rest` below a task's files. */
const readFile = (rest: string) => parseRoute(`/tasks/tsk_2/files${rest}`);

describe("the routes", () => {
  it("read each page of what agents start with, and none that isn't one", () => {
    const paths = [
      "",
      "/all",
      "/all/text",
      "/all/own",
      "/all/reminders",
      "/tools/codex",
      "/all/other",
      "/x/text",
    ];
    expect(
      [...paths, "/all/text/more", "/tools/"].map((rest) => parseRoute(`/presets${rest}`)),
    ).toEqual([
      { name: "presets" },
      { name: "presets", show: { of: "preset", key: "all" } },
      { name: "presets", show: { of: "text" } },
      { name: "presets", show: { of: "own" } },
      { name: "presets", show: { of: "reminders" } },
      { name: "presets", show: { of: "tools", harness: "codex" } },
      undefined,
      undefined,
      undefined,
      { name: "presets", show: { of: "preset", key: "tools" } },
    ]);
  });

  it("read the page of a skill, and none below it or of no name", () => {
    const paths = ["/skills/release-note", "/skills/release-note/more", "/skills/..", "/skills"];
    expect(paths.map((rest) => parseRoute(`/presets${rest}`))).toEqual([
      { name: "presets", show: { of: "skill", name: "release-note" } },
      undefined,
      undefined,
      { name: "presets", show: { of: "preset", key: "skills" } },
    ]);
  });

  it("read the page of the text an agent was given, and none below it", () => {
    const paths = ["/agents/agent_1/told", "/agents/agent_1/told/more", "/agents/../told"];
    expect(paths.map(parseRoute)).toEqual([
      { name: "presets", show: { of: "agent", id: "agent_1" } },
      undefined,
      undefined,
    ]);
  });

  it("read each path the app links to as its route", () => {
    expect(
      [
        "/needs-you",
        "/agents/agt_1",
        "/shells/sh%201",
        "/tasks",
        "/tasks/tsk_2",
        "/settings",
        "/spending",
      ].map(parseRoute),
    ).toEqual([
      { name: "needs-you" },
      { name: "agent", id: "agt_1" },
      { name: "shell", id: "sh 1" },
      { name: "tasks" },
      { name: "task", id: "tsk_2" },
      { name: "settings" },
      { name: "spending" },
    ]);
  });

  it("read the page of the settings at its plugins, and none below it", () => {
    const paths = ["/settings/plugins", "/settings/plugins/", "/settings/plugins/x", "/settings/x"];
    const plugins = { name: "settings", at: "plugins" };
    expect(paths.map(parseRoute)).toEqual([plugins, plugins, undefined, undefined]);
  });

  it("read a path below a task's files as the file at that path of its folder", () => {
    expect(parseRoute("/tasks/tsk_2/files/files/a%20b%2525.md")).toEqual({
      name: "task-file",
      id: "tsk_2",
      path: "files/a b%25.md",
    });
  });

  it("read the path of a task's files, which names none, as its page at them", () => {
    const files = { name: "task", id: "tsk_2", at: "files" };
    expect(["", "/"].map(readFile)).toEqual([files, files]);
    expect(["/tasks/./files", "/tasks/%E0/files"].map(parseRoute)).toEqual([undefined, undefined]);
  });

  it("take a path to a file only if it names one and never steps out of the folder", () => {
    expect(["/..a/b", "/a/..."].map(readFile)).toEqual([
      { name: "task-file", id: "tsk_2", path: "..a/b" },
      { name: "task-file", id: "tsk_2", path: "a/..." },
    ]);
    const refused = ["/%2e%2e/x", "/a/%2E%2E", "/a%2F..%2Fb", "/a//b", "/%E0", "/."];
    expect(refused.map(readFile)).toEqual(refused.map(() => undefined));
  });

  it("read a path below the notebook as the file at it, the notebook itself as its first page, and none that leaves it", () => {
    expect(parseRoute("/notebook/projects/lark/tasks/LK-214/a%20b%2525.md")).toEqual({
      name: "notebook-file",
      path: "projects/lark/tasks/LK-214/a b%25.md",
    });
    expect(["", "/"].map((rest) => parseRoute(`/notebook${rest}`))).toEqual([
      { name: "notebook" },
      { name: "notebook" },
    ]);
    const refused = ["/..", "/a/%2E%2E", "/a%2Fb", "/a//b", "/%E0"];
    expect(refused.map((rest) => parseRoute(`/notebook${rest}`))).toEqual(
      refused.map(() => undefined),
    );
  });

  it("read a path below the notebook that ends in a slash as the folder at it", () => {
    expect(parseRoute("/notebook/projects/lark/a%20b%2525/")).toEqual({
      name: "notebook-folder",
      path: "projects/lark/a b%25",
    });
    const refused = ["/../", "/a/%2E%2E/", "/a//", "//", "/%E0/"];
    expect(refused.map((rest) => parseRoute(`/notebook${rest}`))).toEqual(
      refused.map(() => undefined),
    );
  });

  it("read a path below an agent's files as the agent with that file of the notebook open, and none that leaves it", () => {
    expect(parseRoute("/agents/agt_1/files/tasks/LK-214/a%20b%2525.md")).toEqual({
      name: "agent",
      id: "agt_1",
      file: "tasks/LK-214/a b%25.md",
    });
    const refused = ["", "/", "/..", "/a/%2E%2E", "/a%2Fb", "/a//b", "/%E0"];
    expect(refused.map((rest) => parseRoute(`/agents/agt_1/files${rest}`))).toEqual(
      refused.map(() => undefined),
    );
    expect(parseRoute("/agents/../files/a.md")).toBeUndefined();
  });

  it("read a path with a trailing slash as the path without it", () => {
    expect(["/needs-you/", "/agents/a/", "/tasks/"].map(parseRoute)).toEqual([
      { name: "needs-you" },
      { name: "agent", id: "a" },
      { name: "tasks" },
    ]);
  });

  it("send / to the first screen", () => {
    expect(parseRoute("/")).toEqual(HOME);
    expect(HOME).toEqual({ name: "needs-you" });
  });

  it("take no path but their own", () => {
    expect(
      [
        "",
        "/agents",
        "/agents/",
        "/agents/a/b",
        "/agents/.",
        "/agents/%2e%2e",
        "/Needs-you",
        "/needs%2Dyou",
        "/tasks/%E0",
        "/settingsx",
        "/toString",
        "/constructor/x",
        "/v1/health",
      ].map(parseRoute),
    ).toEqual(Array.from({ length: 13 }, () => undefined));
  });

  it("build a path that reads back as the same route, whatever an id they take holds", () => {
    const routes: Route[] = [
      ...["a/b", "%", "?q#h", " ", "é"].map((id): Route => ({ name: "agent", id })),
      ...sample(anyRoute, { numRuns: 300, seed: 1 }),
    ];
    expect(routes.map((route) => parseRoute(pathOf(route)))).toEqual(routes);
  });
});
