// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, expect, it } from "vitest";
import type { Route } from "../shell/routes.ts";
import { mounted } from "./needs-you/needs.fixture.ts";
import { useNameOf } from "./page-name.ts";

const { mount, unmount } = mounted();
afterEach(unmount);

/** What each of `routes` is called, before any agent is read. */
function named(...routes: (Route | undefined)[]) {
  const said: (string | null)[] = [];
  const Name = ({ route }: { route: Route | undefined }) => {
    said.push(useNameOf(route));
    return null;
  };
  mount().render(routes.map((route, i) => createElement(Name, { key: i, route })));
  return said.slice(0, routes.length);
}

it("calls a page by what the person knows it by, and one with no name to give nothing", () => {
  expect(
    named(
      { name: "tasks" },
      { name: "task", id: "LK-214" },
      { name: "task", id: "task_1" },
      { name: "notebook-file", path: "tasks/LK-214/pictures/a b.png" },
      { name: "agent", id: "agent_1" },
      { name: "presets" },
      undefined,
    ),
  ).toEqual(["Tasks", "LK-214", "the task", "a b.png", "the agent", null, null]);
});
