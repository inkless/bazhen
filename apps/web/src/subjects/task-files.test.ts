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
  type NotebookFile,
  type Read,
  placeOf,
  useFilesElsewhere,
  useFolderFile,
  useFolderFiles,
  useNotebook,
  useNotebookFile,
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
  const leave = () => act(async () => root.render(null));
  const asked = () => fake.sent.flatMap((sent) => ("path" in sent ? [sent.path] : []));
  return { draw, leave, asked, last: () => seen.at(-1), seen, unpair: () => fake.unpair() };
}

const files = ({ id }: { id: string }): Read<FolderFiles> => useFolderFiles({ of: "task", id });
const filesOf = ({ of }: Pick<Folder, "of">) => useFolderFiles({ of, id: "a/1" });
const refused = () => {
  const failure = Promise.reject(new Error("no answer"));
  failure.catch(() => undefined);
  return failure;
};

describe("the notebook", () => {
  it("is read once it is wanted and as the person comes back to the page, and not every so often", async () => {
    const all = { folders: [], more: false };
    const { draw, last, asked } = probe(
      ({ isWanted }: { isWanted: boolean }) => useNotebook(isWanted),
      all,
      all,
    );
    await draw({ isWanted: false });
    expect(asked()).toEqual([]);
    await draw({ isWanted: true });
    expect(last()).toEqual({
      from: "/v1/notebook",
      read: { status: "ready", data: all },
      at: Date.now(),
    });
    await pass(120_000);
    expect(asked()).toEqual(["/v1/notebook"]);
    await act(async () => document.dispatchEvent(new Event("visibilitychange")));
    expect(asked()).toEqual(["/v1/notebook", "/v1/notebook"]);
  });
});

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

  it("are those read last as the person comes back within 5 minutes, and still being read", async () => {
    const { draw, leave, last, seen } = probe(files, list(file()), refused(), refused());
    await draw({ id: "task_1" });
    await leave();
    await pass(299_999);
    const before = seen.length;
    await draw({ id: "task_1" });
    expect(seen[before]).toEqual({ status: "reading", data: list(file()) });
    expect(last()).toEqual({ status: "failed", message: "no answer", data: list(file()) });
    await leave();
    await pass(1);
    const later = seen.length;
    await draw({ id: "task_1" });
    expect(seen[later]).toEqual({ status: "reading" });
  });

  it("are read anew once the daemon refuses this browser", async () => {
    const { draw, leave, seen, unpair } = probe(files, list(file()), list(file()));
    await draw({ id: "task_1" });
    await leave();
    unpair();
    const before = seen.length;
    await draw({ id: "task_1" });
    expect(seen[before]).toEqual({ status: "reading" });
  });

  it("are kept of the last 40 folders alone", async () => {
    const { draw, leave, seen } = probe(files, ...Array.from({ length: 43 }, () => list(file())));
    const firstOf = async (n: number) => {
      const before = seen.length;
      await draw({ id: `task_${n}` });
      await leave();
      return seen[before];
    };
    for (let n = 0; n <= 40; n += 1) await firstOf(n);
    expect([await firstOf(1), await firstOf(0)]).toEqual([
      { status: "reading", data: list(file()) },
      { status: "reading" },
    ]);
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

const page = ({ path }: { path: string }) => useNotebookFile(path);

/** What the daemon says of the file at `address`, in a folder of `files`. */
const shelved = (address: string, ...beside: FolderFile[]): NotebookFile => ({
  address,
  folder: { path: "tasks/a", project: null, below: "a", task: null, files: beside, more: false },
});

describe("a file of the notebook", () => {
  const odd = file({ path: "b c.md", address: "tasks/a/b%20c.md" });

  it("is asked for by its path, and stands among its folder's files while it is read", async () => {
    const reply = shelved(odd.address, file(), odd);
    const { draw, seen, last, asked } = probe(page, shelved("tasks/a/plan.md", file(), odd), reply);
    await draw({ path: "tasks/a/plan.md" });
    const before = seen.length;
    await draw({ path: "tasks/a/b c.md" });
    expect(seen[before]).toEqual({ status: "ready", data: reply });
    expect(last()).toEqual({ status: "ready", data: reply });
    expect(asked()).toEqual(["/v1/notebook/tasks/a/plan.md", "/v1/notebook/tasks/a/b%20c.md"]);
  });

  it("isn't taken for one of the folder shown before that doesn't have it", async () => {
    const { draw, seen } = probe(page, shelved("tasks/a/plan.md", file()), refused());
    await draw({ path: "tasks/a/plan.md" });
    const before = seen.length;
    await draw({ path: "tasks/b/plan.md" });
    expect(seen[before]).toEqual({ status: "reading" });
  });

  it("says by the daemon's code why it can't be read, where the daemon said", async () => {
    const said = Object.assign(new Error("no such file"), { problem: { code: "not_found" } });
    const none = Promise.reject(said);
    none.catch(() => undefined);
    const { draw, last } = probe(page, none);
    await draw({ path: "gone.md" });
    expect(last()).toEqual({ status: "failed", message: "no such file", code: "not_found" });
  });

  it("is at its address with the escapes read, or as they are where they can't be", () => {
    expect([odd, { address: "a/%E0.md" }].map(placeOf)).toEqual(["tasks/a/b c.md", "a/%E0.md"]);
  });
});

const open = (props: FolderFile): Read<FileContent> => useFolderFile(props, false);
const openPage = (props: FolderFile): Read<FileContent> => useFolderFile(props, true);
const MB = 1024 * 1024;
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

  it("is read up to 1 MB of a text, and 10 MB of a web page", async () => {
    const readOf = async (use: typeof open, bytes: number) => {
      const { draw, last } = probe(use, "x".repeat(bytes));
      await draw(file());
      return last();
    };
    const text = { status: "ready", data: { is: "text" } };
    const tooLarge = { status: "ready", data: { is: "too-large" } };
    expect(await readOf(open, MB)).toMatchObject(text);
    expect(await readOf(open, MB + 1)).toEqual(tooLarge);
    expect(await readOf(openPage, 10 * MB)).toMatchObject(text);
    expect(await readOf(openPage, 10 * MB + 1)).toEqual(tooLarge);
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

const at = (address: string) => file({ path: address.slice(8), address });
/** The answer for the first of `those`, all of one folder. */
const folderWith = (...those: FolderFile[]): NotebookFile => ({
  address: those[0]?.address ?? "",
  folder: { path: "tasks/b", project: null, below: "b", task: null, files: those, more: false },
});
const missing = () => {
  const problem = { code: "not_found", message: "no such file" };
  const failure = Promise.reject(Object.assign(new Error(problem.message), { problem }));
  failure.catch(() => undefined);
  return failure;
};
const elsewhere = ({ paths }: { paths: readonly string[] }) => {
  const { files: those, areFound } = useFilesElsewhere(paths);
  return [those.map(({ path, address }) => `${path} at ${address}`), areFound];
};

describe("files elsewhere in the notebook", () => {
  it("are found by their paths, each folder listed once, and one that isn't there left out", async () => {
    const answers = [folderWith(at("tasks/b/a b.png"), at("tasks/b/c.png")), missing()];
    const { draw, last, asked } = probe(elsewhere, ...answers);
    await draw({ paths: ["tasks/b/a b.png", "tasks/b/c.png", "tasks/x/gone.png"] });
    expect(last()).toEqual([
      ["tasks/b/a b.png at tasks/b/a b.png", "tasks/b/c.png at tasks/b/c.png"],
      true,
    ]);
    expect(asked()).toEqual(["/v1/notebook/tasks/b/a%20b.png", "/v1/notebook/tasks/x/gone.png"]);
    await pass(60_000);
    expect(asked()).toHaveLength(2);
  });

  it("are at the address they have now, by the path that was asked for", async () => {
    const { draw, last } = probe(elsewhere, folderWith(at("projects/lark/tasks/b/a.png")));
    await draw({ paths: ["tasks/b/a.png"] });
    expect(last()).toEqual([["tasks/b/a.png at projects/lark/tasks/b/a.png"], true]);
  });

  it("are looked for in no more than 10 folders", async () => {
    const paths = Array.from({ length: 12 }, (_, i) => `tasks/${i}/a.png`);
    const { draw, last, asked } = probe(elsewhere, ...paths.map((path) => folderWith(at(path))));
    await draw({ paths });
    expect([asked().length, last()?.[1]]).toEqual([10, true]);
  });

  it("are looked for again every 15 s while a folder can't be listed, and no more once it is", async () => {
    const { draw, last, asked } = probe(elsewhere, refused(), folderWith(at("tasks/b/a.png")));
    await draw({ paths: ["tasks/b/a.png"] });
    expect(last()).toEqual([[], true]);
    await pass(15_000);
    expect(last()).toEqual([["tasks/b/a.png at tasks/b/a.png"], true]);
    await pass(30_000);
    expect(asked()).toHaveLength(2);
  });

  it("stand where their folder can't be listed again, and go once it says they aren't there", async () => {
    const { draw, last } = probe(elsewhere, folderWith(at("tasks/b/a.png")), refused(), missing());
    await draw({ paths: ["tasks/b/a.png"] });
    await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
    expect(last()).toEqual([["tasks/b/a.png at tasks/b/a.png"], true]);
    await pass(15_000);
    expect(last()).toEqual([[], true]);
  });

  it("aren't asked for where there are none, and stand while others are looked for", async () => {
    const { draw, last, asked } = probe(
      elsewhere,
      folderWith(at("tasks/b/a.png")),
      new Promise(() => undefined),
    );
    await draw({ paths: [] });
    expect([last(), asked()]).toEqual([[[], true], []]);
    await draw({ paths: ["tasks/b/a.png"] });
    await draw({ paths: ["tasks/b/a.png", "tasks/c/d.png"] });
    expect(last()).toEqual([["tasks/b/a.png at tasks/b/a.png"], false]);
  });
});
