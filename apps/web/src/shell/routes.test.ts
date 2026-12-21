import { type Arbitrary, constant, constantFrom, oneof, sample, string, tuple } from "fast-check";
import { describe, expect, it } from "vitest";
import { HOME, parseRoute, pathOf, type Route } from "./routes.ts";

const anyRoute: Arbitrary<Route> = oneof(
  constant<Route>({ name: "needs-you" }),
  constant<Route>({ name: "tasks" }),
  constant<Route>({ name: "settings" }),
  tuple(
    constantFrom("agent", "shell", "task"),
    string({ minLength: 1 }).filter((id) => id !== "." && id !== ".."),
  ).map(([name, id]): Route => ({ name, id })),
);

describe("the routes", () => {
  it("read each path the app links to as its route", () => {
    expect(
      ["/needs-you", "/agents/agt_1", "/shells/sh%201", "/tasks", "/tasks/tsk_2", "/settings"].map(
        parseRoute,
      ),
    ).toEqual([
      { name: "needs-you" },
      { name: "agent", id: "agt_1" },
      { name: "shell", id: "sh 1" },
      { name: "tasks" },
      { name: "task", id: "tsk_2" },
      { name: "settings" },
    ]);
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
