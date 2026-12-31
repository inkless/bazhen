// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { mayBeDone, useStartPreview, useLaunchActions } from "./launch.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** Renders `use` for each input `draw` is given, over a client that answers `reply`. */
function mount<In, Out>(use: (input: In) => Out, reply: () => unknown) {
  const fake = fakeSubjects(reply);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: Out[] = [];
  const Probe = ({ input }: { input: In }) => {
    seen.push(use(input));
    return null;
  };
  /** Draws with each of `inputs` in turn, then lets a short timer, and what it asks, settle. */
  const draw = async (...inputs: In[]) => {
    for (const input of inputs) {
      act(() => root.render(createElement(fake.Provide, null, createElement(Probe, { input }))));
    }
    await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
  };
  const posted = () => fake.sent.filter((s) => s.type === "act");
  return { draw, seen, posted, reads: fake.reads };
}

const failed = (code: string | null) => ({ problem: { code, message: "no" } });

describe("useLaunchActions", () => {
  it("posts what was chosen under the key given, and gives the new agent's id", async () => {
    const id = wireId("agent", 4);
    const page = mount(useLaunchActions, () => ({ agentId: id, terminalId: null, eventIds: [] }));
    await page.draw(undefined);
    const asked = { harness: "codex", cwd: "~/src/lark", name: "wren" } as const;
    const got = await page.seen[0]?.launch(asked, "key-a");
    expect([got, page.posted()]).toEqual([
      { id, effortUnchecked: false },
      [{ type: "act", path: "/v1/agents", body: asked, key: "key-a" }],
    ]);
  });
});

describe("a new agent's name", () => {
  it("is asked for once, as the word that it started waits on it", async () => {
    const page = mount(useLaunchActions, () => Promise.reject(new Error("too busy")));
    await page.draw(undefined);
    const failure = await page.seen[0]?.nameOf(wireId("agent", 4)).catch(String);
    expect([failure, page.reads]).toEqual(["Error: too busy", [{ once: true }]]);
  });
});

describe("useStartPreview in a project", () => {
  it("asks again for the same folder in another project", async () => {
    const page = mount((project: string) => useStartPreview("~/lark", project, 5), named);
    await page.draw("lark");
    await page.draw("fern");
    expect(page.posted().map((p) => p.body)).toEqual([
      { cwd: "~/lark", project: "lark" },
      { cwd: "~/lark", project: "fern" },
    ]);
  });
});

describe("mayBeDone", () => {
  it("holds for no answer and for one that couldn't tell, and for no refusal", () => {
    const codes = [null, "unavailable", "launch_failed", "conflict", "invalid_request"];
    expect(codes.map((code) => mayBeDone(failed(code)))).toEqual([true, true, false, false, false]);
  });
});

const named = () => ({ name: "lark-3", project: "lark" });
const noFolder = () => Promise.reject(failed("invalid_request"));
const noAnswer = () => Promise.reject(failed("unavailable"));

describe("useStartPreview", () => {
  it("asks for the folder typed last alone, once it has stood", async () => {
    const page = mount((cwd: string) => useStartPreview(cwd, undefined, 5), named);
    await page.draw("", "~/l", "~/lark");
    expect([page.posted().map((p) => p.body), page.seen.at(-1)]).toEqual([
      [{ cwd: "~/lark" }],
      { name: "lark-3", refusal: null },
    ]);
  });

  it("gives no name for a folder other than the one it was answered for", async () => {
    const page = mount((cwd: string) => useStartPreview(cwd, undefined, 5), named);
    await page.draw("~/lark");
    const before = page.seen.length;
    await page.draw("");
    expect(page.seen.slice(before)).toEqual([{ name: null, refusal: null }]);
  });

  it("gives why the daemon refuses a folder, for that folder alone", async () => {
    const page = mount((cwd: string) => useStartPreview(cwd, undefined, 5), noFolder);
    await page.draw("~/nowhere");
    const refused = page.seen.at(-1);
    await page.draw("");
    expect([refused, page.seen.at(-1)]).toEqual([
      { name: null, refusal: failed("invalid_request") },
      { name: null, refusal: null },
    ]);
  });

  it("keeps why a folder is refused while the project given with it changes", async () => {
    const page = mount((project: string) => useStartPreview("~/nowhere", project, 5), noFolder);
    await page.draw("lark");
    const before = page.seen.length;
    await page.draw("larks");
    const since = page.seen.slice(before).map(({ refusal }) => refusal === null);
    expect([page.posted().length, since.length > 0, since.includes(true)]).toEqual([
      2,
      true,
      false,
    ]);
  });

  it("says nothing of the folder when the daemon couldn't look", async () => {
    const page = mount((cwd: string) => useStartPreview(cwd, undefined, 5), noAnswer);
    await page.draw("~/lark");
    expect([page.posted().length, page.seen.at(-1)]).toEqual([1, { name: null, refusal: null }]);
  });
});
