// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { useProjectActions, useSavedProjects } from "./projects.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** Renders `use` over a client that answers `reply`. */
function mount<Out>(use: () => Out, reply?: () => unknown) {
  const fake = fakeSubjects(reply);
  const seen: Out[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const Probe = () => {
    seen.push(use());
    return null;
  };
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  return { fake, seen };
}

const row = (n: number, name: unknown) => ({
  id: wireId("proj", n),
  name,
  folder: "/src/lark",
  createdAt: "2026-12-20T10:00:00.000Z",
});

describe("useSavedProjects", () => {
  it("gives the projects in the daemon's order, leaving out one it can't read", () => {
    const { fake, seen } = mount(useSavedProjects);
    const projects = [row(2, "fern"), row(3, 7), row(1, "lark")];
    const asked = fake.sent.filter((s) => s.type === "open");
    for (const { sub } of asked) act(() => fake.view(sub, { fields: {}, lists: { projects } }));
    expect([asked.map((s) => s.view), seen.at(-1)]).toEqual([
      ["work.projects"],
      expect.objectContaining({
        data: [
          expect.objectContaining({ name: "fern" }),
          expect.objectContaining({ name: "lark", folder: "/src/lark" }),
        ],
      }),
    ]);
  });
});

describe("useProjectActions", () => {
  it("saves a project under the key given, and gives it as the daemon keeps it", async () => {
    const id = wireId("proj", 1);
    const made = { projectId: id, name: "lark", folder: "/home/ana/lark", eventIds: [1] };
    const { fake, seen } = mount(useProjectActions, () => made);
    const saved = await seen[0]?.save({ name: "lark", folder: "~/lark" }, "key-a");
    expect([saved, fake.sent.filter((s) => s.type === "act")]).toEqual([
      { id, name: "lark", folder: "/home/ana/lark" },
      [
        {
          type: "act",
          path: "/v1/projects",
          body: { name: "lark", folder: "~/lark" },
          key: "key-a",
        },
      ],
    ]);
  });
});
