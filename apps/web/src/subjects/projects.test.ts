// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import {
  fromHome,
  useHomeFolder,
  useProjectActions,
  useProjectRows,
  useSuggestedLetters,
} from "./projects.ts";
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
  const again = () =>
    act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  again();
  return { fake, seen, again };
}

const row = (n: number, name: unknown) => ({
  id: wireId("proj", n),
  name,
  folder: "/src/lark",
  createdAt: "2026-12-20T10:00:00.000Z",
});

describe("useProjectRows", () => {
  it("gives the projects in the daemon's order, leaving out one it can't read", () => {
    const { fake, seen } = mount(useProjectRows);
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
  it("makes a project under the key given, and gives it as the daemon keeps it", async () => {
    const id = wireId("proj", 1);
    const made = { projectId: id, name: "lark", folder: "/home/ana/lark", eventIds: [1] };
    const { fake, seen } = mount(useProjectActions, () => made);
    const answered = await seen[0]?.make(
      { name: "lark", folder: "~/lark", worktrees: true },
      "key-a",
    );
    expect([answered, fake.sent.filter((s) => s.type === "act")]).toEqual([
      { id, name: "lark", folder: "/home/ana/lark" },
      [
        {
          type: "act",
          path: "/v1/projects",
          body: { name: "lark", folder: "~/lark", worktrees: true },
          key: "key-a",
        },
      ],
    ]);
  });
});

describe("useProjectActions' change and forget", () => {
  it("changes only what it is given, and forgets, each under its key", async () => {
    const id = wireId("proj", 1);
    const done = { projectId: id, name: "lark", folder: "/lark", eventIds: [] };
    const { fake, seen } = mount(useProjectActions, () => done);
    await seen[0]?.change(id, { worktrees: false }, "key-a");
    await seen[0]?.forget(id, "key-b");
    expect(fake.sent.filter((s) => s.type === "act")).toEqual([
      { type: "act", path: `/v1/projects/${id}/set`, body: { worktrees: false }, key: "key-a" },
      { type: "act", path: `/v1/projects/${id}/forget`, body: {}, key: "key-b" },
    ]);
  });
});

describe("the home folder", () => {
  it("is the daemon's, and unknown from one that doesn't say", () => {
    const { fake, seen } = mount(useHomeFolder);
    const tell = (fields: Record<string, unknown>) => {
      for (const s of fake.sent.filter((one) => one.type === "open")) {
        act(() => fake.view(s.sub, { fields, lists: { projects: [] } }));
      }
      return seen.at(-1);
    };
    expect([seen.at(-1), tell({ home: "/home/ana" }), tell({})]).toEqual([null, "/home/ana", null]);
  });

  it("is ~ at the start of a folder in it, and of no other", () => {
    const folders = ["/home/ana", "/home/ana/lark", "/home/anabel", "/srv/home/ana/x"];
    expect([
      folders.map((folder) => fromHome(folder, "/home/ana")),
      fromHome("/srv", "/"),
      fromHome("/srv", null),
    ]).toEqual([["~", "~/lark", "/home/anabel", "/srv/home/ana/x"], "/srv", "/srv"]);
  });
});

describe("useProjectActions' move", () => {
  it("puts a project before another, or last, under the key given", async () => {
    const [id, other] = [wireId("proj", 1), wireId("proj", 2)];
    const done = { projectId: id, name: "lark", folder: "/lark", eventIds: [] };
    const { fake, seen } = mount(useProjectActions, () => done);
    await seen[0]?.move(id, other, "key-a");
    await seen[0]?.move(id, null, "key-b");
    const path = `/v1/projects/${id}/move`;
    expect(fake.sent.filter((s) => s.type === "act")).toEqual([
      { type: "act", path, body: { before: other }, key: "key-a" },
      { type: "act", path, body: {}, key: "key-b" },
    ]);
  });
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

describe("useSuggestedLetters", () => {
  it("reads a name's letters, and says when those it has are of the name before", async () => {
    const body = { fields: { prefix: "WL" }, lists: {} };
    let name = "willow & co";
    const { fake, seen, again } = mount(
      () => useSuggestedLetters(name, 0),
      () => ({ at: 1, body }),
    );
    await settle();
    const read = seen.at(-1);
    name = "wren";
    again();
    expect([fake.sent, read, seen.at(-1)]).toEqual([
      [expect.objectContaining({ path: "/v1/views/work.prefix?name=willow%20%26%20co" })],
      expect.objectContaining({ letters: "WL", isOfName: true }),
      expect.objectContaining({ letters: "WL", isOfName: false }),
    ]);
  });

  it("asks nothing for no name, and has no letters where they can't be read", async () => {
    let name = "";
    const { fake, seen, again } = mount(
      () => useSuggestedLetters(name, 0),
      () => Promise.reject(new Error("no answer")),
    );
    await settle();
    const before = fake.sent.length;
    name = "willow";
    again();
    await settle();
    expect([before, fake.sent.length, seen.at(-1)]).toEqual([
      0,
      1,
      expect.objectContaining({ letters: "", isOfName: false }),
    ]);
  });

  it("asks again for a name's letters, those it had not being the name's until then", async () => {
    const prefixes = ["WL", "WI"];
    const { seen } = mount(
      () => useSuggestedLetters("willow", 0),
      () => ({ at: 1, body: { fields: { prefix: prefixes.shift() }, lists: {} } }),
    );
    await settle();
    act(() => seen.at(-1)?.askAgain());
    const asked = seen.at(-1);
    await settle();
    expect([asked, seen.at(-1)]).toEqual([
      expect.objectContaining({ letters: "WL", isOfName: false }),
      expect.objectContaining({ letters: "WI", isOfName: true }),
    ]);
  });
});
