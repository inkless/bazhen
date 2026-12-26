// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeSubjects } from "./subjects.fixture.ts";
import {
  type FileContent,
  type Folder,
  type FolderFile,
  type FolderFiles,
  type Read,
  useFolderFile,
  useFolderFiles,
} from "./task-files.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  vi.useRealTimers();
});

const file = (over: Partial<FolderFile> = {}): FolderFile => ({
  path: "plan.md",
  address: "tasks/a/plan.md",
  bytes: 4,
  modifiedAt: "2026-12-20T10:00:00.000Z",
  kept: false,
  ...over,
});
const list = (...files: FolderFile[]): FolderFiles => ({ files, more: false });

const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

/** Draws what `use` gives of the last props drawn, each read answered by the next of `replies`. */
function probe<P extends object, T>(use: (props: P) => T, ...replies: unknown[]) {
  const fake = fakeSubjects(() => replies.shift());
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: T[] = [];
  const Probe = ({ props }: { props: P }) => {
    seen.push(use(props));
    return null;
  };
  const draw = (props: P) =>
    act(async () =>
      root.render(createElement(fake.Provide, null, createElement(Probe, { props }))),
    );
  const asked = () => fake.sent.flatMap((sent) => ("path" in sent ? [sent.path] : []));
  return { draw, asked, last: () => seen.at(-1), seen };
}

const files = ({ id }: { id: string }): Read<FolderFiles> => useFolderFiles({ of: "task", id });
const filesOf = ({ of }: Pick<Folder, "of">) => useFolderFiles({ of, id: "a/1" });
const refused = () => {
  const failure = Promise.reject(new Error("no answer"));
  failure.catch(() => undefined);
  return failure;
};

describe("a task's files", () => {
  it("are listed again every 15 s, and drawn again only once the list says something else", async () => {
    const one = list(file());
    const two = list(file(), file({ path: "a", address: "a" }));
    const { draw, last, asked } = probe(files, one, list(file()), two);
    await draw({ id: "task_1" });
    const first = last();
    expect(first).toEqual({ status: "ready", data: one });
    await pass(15_000);
    expect(last()).toBe(first);
    await pass(15_000);
    expect(last()).toEqual({ status: "ready", data: two });
    expect(asked()).toEqual(Array.from({ length: 3 }, () => "/v1/tasks/task_1/files"));
  });

  it("are an agent's own where its folder is asked for, and not those of a task with its id", async () => {
    const { draw, seen, asked } = probe(filesOf, list(file()), refused());
    await draw({ of: "task" });
    const before = seen.length;
    await draw({ of: "agent" });
    expect(seen[before]).toEqual({ status: "reading" });
    expect(asked()).toEqual(["/v1/tasks/a%2F1/files", "/v1/agents/a%2F1/files"]);
  });

  it("stand when they can't be listed again, with why", async () => {
    const { draw, last } = probe(files, list(file()), refused());
    await draw({ id: "task_1" });
    await pass(15_000);
    expect(last()).toEqual({ status: "failed", message: "no answer", data: list(file()) });
  });

  it("aren't those of the task shown before", async () => {
    const { draw, last, seen } = probe(files, list(file()), refused());
    await draw({ id: "task_1" });
    const before = seen.length;
    await draw({ id: "task_2" });
    expect(seen[before]).toEqual({ status: "reading" });
    expect(last()).toEqual({ status: "failed", message: "no answer" });
  });
});

const open = (props: FolderFile): Read<FileContent> => useFolderFile(props);
const holds = (text: string) => ({ status: "ready", data: { is: "text", text } });

describe("a file of a task", () => {
  it("is read again once the list says it was written to, and shows what it held meanwhile", async () => {
    const { draw, last, asked, seen } = probe(open, "one", "two");
    await draw(file());
    expect(last()).toEqual(holds("one"));
    const before = seen.length;
    await draw(file({ modifiedAt: "2026-12-20T10:01:00.000Z" }));
    expect(seen[before]).toEqual(holds("one"));
    expect(last()).toEqual(holds("two"));
    expect(asked()).toEqual(Array.from({ length: 2 }, () => "/v1/files/tasks/a/plan.md"));
  });

  it("is asked for again every 15 s while it can't be read, and no more once it is", async () => {
    const { draw, last, asked } = probe(open, refused(), refused(), "one", "two");
    await draw(file());
    await pass(15_000);
    expect(last()).toEqual({ status: "failed", message: "no answer" });
    await pass(15_000);
    expect(last()).toEqual(holds("one"));
    await pass(30_000);
    expect([last(), asked().length]).toEqual([holds("one"), 3]);
  });

  it("isn't shown in another's place while that one is read", async () => {
    const { draw, last, seen } = probe(open, "one", "two");
    await draw(file());
    const before = seen.length;
    await draw(file({ path: "b", address: "tasks/a/b" }));
    expect(seen[before]).toEqual({ status: "reading" });
    expect(last()).toEqual(holds("two"));
  });
});
