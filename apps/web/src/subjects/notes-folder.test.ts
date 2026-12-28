// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { useNotesFolder } from "./notes-folder.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const has = (folder: string | null) => ({ folder, path: null, set: false, presetFolder: null });

/** Reads the folder of the last agent drawn, each read answered by the next of `replies`. */
function reading(...replies: unknown[]) {
  const fake = fakeSubjects(() => replies.shift());
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: (string | null)[] = [];
  const latest: ReturnType<typeof useNotesFolder>[] = [];
  const Reads = ({ id }: { id: string }) => {
    const now = useNotesFolder(id);
    latest.push(now);
    seen.push(now.notes?.folder ?? null);
    return null;
  };
  const draw = (id: string) =>
    act(async () => root.render(createElement(fake.Provide, null, createElement(Reads, { id }))));
  const asked = () => fake.sent.flatMap((sent) => ("path" in sent ? [sent.path] : []));
  const set = (folder: string | null) => act(async () => latest.at(-1)?.set(folder));
  const bodies = () => fake.sent.flatMap((sent) => (sent.type === "act" ? [sent.body] : []));
  return { draw, asked, seen, last: () => seen.at(-1), set, bodies };
}

describe("useNotesFolder", () => {
  it("is the agent's folder once it is read, and never that of the agent shown before", async () => {
    const { draw, asked, seen, last } = reading(has("lark/notes/size"), has("notes/router"));
    await draw("a/1");
    expect([seen[0], last()]).toEqual([null, "lark/notes/size"]);
    const before = seen.length;
    await draw("b");
    expect([seen[before], last()]).toEqual([null, "notes/router"]);
    expect(asked()).toEqual(["/v1/agents/a%2F1/notes-folder", "/v1/agents/b/notes-folder"]);
  });

  it("is what setting it answered at once, then what is read again after it", async () => {
    const page = reading(has("lark/a"), has("lark/b"), has("lark/c"));
    await page.draw("a");
    const before = page.seen.length;
    await page.set("lark/b");
    expect([page.bodies(), page.seen.slice(before)]).toEqual([
      [{ folder: "lark/b" }],
      ["lark/b", "lark/c"],
    ]);
  });

  it("stays as it was where setting it is refused, which it says", async () => {
    const refused = Promise.reject(new Error("no project is called lurk"));
    refused.catch(() => undefined);
    const page = reading(has("lark/a"), refused);
    await page.draw("a");
    await expect(page.set("lurk/a")).rejects.toThrow("no project is called lurk");
    expect(page.last()).toBe("lark/a");
  });

  it("is none for an agent that has none, and where it can't be read", async () => {
    const refused = Promise.reject(new Error("no answer"));
    refused.catch(() => undefined);
    const { draw, last } = reading(has(null), refused);
    await draw("a");
    const none = last();
    await draw("b");
    expect([none, last()]).toEqual([null, null]);
  });
});
