// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fileRow, folderRow, levelsOf } from "./notebook-level.fixture.ts";
import { type Levels, type Parts, useLevels } from "./notebook-level.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const settle = () => act(() => new Promise<void>((resolve) => void setTimeout(resolve, 0)));

/** The levels at `first`, read of what `answer` answers, and what they are later. */
async function reading(answer: (path: string) => unknown, first: readonly string[], kept?: Parts) {
  const fake = fakeSubjects(answer);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  let seen: Levels | undefined;
  const Reads = ({ paths }: { paths: readonly string[] }) => {
    seen = useLevels(paths, kept);
    return null;
  };
  const want = async (paths: readonly string[]) => {
    act(() => root.render(createElement(fake.Provide, null, createElement(Reads, { paths }))));
    await settle();
  };
  await want(first);
  const names = (path: string) => {
    const read = seen?.levels.get(path);
    return read && "data" in read ? read.data?.rows.map(({ name }) => name) : read?.status;
  };
  const asked = () => fake.sent.flatMap((sent) => (sent.type === "get" ? [sent.path] : []));
  return { fake, want, names, asked, levels: () => seen };
}

const at = (path: string, after?: string) =>
  `/v1/notebook-level?${new URLSearchParams({ at: path, ...(after && { after }) }).toString()}`;

describe("useLevels", () => {
  it("reads each folder once it is wanted, and only then", async () => {
    const answer = levelsOf({ "": [folderRow("a b")], "a b": [fileRow("a b/x.md")] });
    const { want, names, asked } = await reading(answer, [""]);
    expect([names(""), names("a b"), asked()]).toEqual([["a b"], undefined, [at("")]]);
    await want(["", "a b"]);
    expect([names("a b"), asked()]).toEqual([["x.md"], [at(""), at("a b")]]);
  });

  it("reads on from the last name shown, and all of what is shown again later", async () => {
    let rows = Array.from({ length: 5 }, (_, i) => fileRow(`${i}.md`));
    const { names, levels, asked, fake } = await reading(
      (path) => levelsOf({ "": rows }, 2)(path),
      [""],
    );
    expect(names("")).toEqual(["0.md", "1.md"]);
    act(() => levels()?.showMore(""));
    await settle();
    expect([names(""), asked().at(-1)]).toEqual([["0.md", "1.md", "2.md", "3.md"], at("", "1.md")]);
    rows = rows.slice(1);
    act(() => fake.up());
    await settle();
    expect(names("")).toEqual(["1.md", "2.md", "3.md", "4.md"]);
  });

  it("shows as much of a folder as was shown before, where that is kept", async () => {
    const rows = Array.from({ length: 5 }, (_, i) => fileRow(`${i}.md`));
    const kept: Parts = new Map();
    const first = await reading(levelsOf({ "": rows }, 2), [""], kept);
    act(() => first.levels()?.showMore(""));
    await settle();
    const { names } = await reading(levelsOf({ "": rows }, 2), [""], kept);
    expect(names("")).toEqual(["0.md", "1.md", "2.md", "3.md"]);
  });

  it("asks for the same part again where it couldn't be read, not for one more", async () => {
    const rows = Array.from({ length: 9 }, (_, i) => fileRow(`${i}.md`));
    const there = levelsOf({ "": rows }, 2);
    let answer: (path: string) => unknown = there;
    const { names, levels } = await reading((path) => answer(path), [""]);
    answer = () => Promise.reject(new Error("the disk is gone"));
    act(() => levels()?.showMore(""));
    await settle();
    answer = there;
    act(() => levels()?.showMore(""));
    await settle();
    expect(names("")).toEqual(["0.md", "1.md", "2.md", "3.md"]);
  });

  it("keeps what was read of a folder where it can't be read again, with why", async () => {
    let answer: (path: string) => unknown = levelsOf({ "": [fileRow("a.md")] });
    const { names, fake, ...page } = await reading((path) => answer(path), [""]);
    answer = () => Promise.reject(new Error("the disk is gone"));
    act(() => fake.up());
    await settle();
    expect([names(""), page.levels()?.levels.get("")]).toEqual([
      ["a.md"],
      expect.objectContaining({ status: "failed", message: "the disk is gone" }),
    ]);
  });

  it("gives the same levels while a folder reads the same", async () => {
    const { levels, fake } = await reading(levelsOf({ "": [fileRow("a.md")] }), [""]);
    const before = levels()?.levels;
    act(() => fake.up());
    await settle();
    expect(levels()?.levels).toBe(before);
  });
});
