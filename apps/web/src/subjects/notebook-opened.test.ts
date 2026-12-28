// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { OPENED, openedFile, openedLast } from "./notebook-opened.fixture.ts";
import { type OpenedLast, useOpenedLast, useSaidOpened } from "./notebook-opened.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const settle = () => act(() => new Promise<void>((resolve) => void setTimeout(resolve, 0)));

/** A component that draws nothing, over what `answer` answers. */
function over<P extends object>(answer: (path: string) => unknown, Draws: (props: P) => null) {
  const fake = fakeSubjects(answer);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const draw = async (props: P) => {
    act(() => root.render(createElement(fake.Provide, null, createElement(Draws, props))));
    await settle();
  };
  return { fake, draw };
}

type Asked = { project?: string | null; isWanted?: boolean };

function reading(answer: (path: string) => unknown) {
  let seen: OpenedLast | undefined;
  const { fake, draw } = over(answer, ({ project, isWanted = true }: Asked) => {
    seen = useOpenedLast(project, isWanted);
    return null;
  });
  const asked = () => fake.sent.flatMap((sent) => (sent.type === "get" ? [sent.path] : []));
  const paths = () => seen?.files?.map(({ path }) => path);
  return { fake, draw, asked, paths, clear: () => seen?.clear() };
}

describe("useOpenedLast", () => {
  it("reads those of the project, of none and of all, and none of another's meanwhile", async () => {
    const { draw, paths, asked } = reading(openedLast(OPENED));
    await draw({ project: null });
    expect(paths()).toEqual(["notes.md"]);
    const drawn = draw({ project: "larkspur" });
    expect(paths()).toBeUndefined();
    await drawn;
    expect(paths()).toHaveLength(4);
    await draw({});
    expect(paths()).toHaveLength(5);
    expect(asked()).toEqual([
      "/v1/notebook-opened?project=",
      "/v1/notebook-opened?project=larkspur",
      "/v1/notebook-opened",
    ]);
  });

  it("asks for nothing until they are wanted, and again as the person comes back", async () => {
    const { draw, asked } = reading(openedLast(OPENED));
    await draw({ isWanted: false });
    expect(asked()).toEqual([]);
    await draw({});
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
    await settle();
    expect(asked()).toHaveLength(2);
  });

  it("has none where they can't be read, so nothing waits for them", async () => {
    const { draw, paths } = reading(() => Promise.reject(new Error("the disk is gone")));
    await draw({});
    expect(paths()).toEqual([]);
  });

  it("has none once they are cleared, and what is opened after that", async () => {
    let answer = openedLast(OPENED);
    const { draw, paths, clear, fake } = reading((path) => answer(path));
    await draw({});
    await act(async () => clear());
    expect(paths()).toEqual([]);
    answer = openedLast([openedFile("projects/larkspur", "new.md", 0)]);
    act(() => fake.up());
    await settle();
    expect(paths()).toEqual(["new.md"]);
  });

  it("keeps them where they can't be cleared, and says why", async () => {
    const { draw, paths, clear } = reading(openedLast(OPENED, "the disk is full"));
    await draw({});
    await expect(clear()).rejects.toThrow("the disk is full");
    expect(paths()).toHaveLength(5);
  });
});

describe("useSaidOpened", () => {
  it("says each page once as it comes, with a key of its own, and nothing of a failure", async () => {
    const { draw, fake } = over(
      () => Promise.reject(new Error("the disk is full")),
      ({ address }: { address: string | null }) => {
        useSaidOpened(address);
        return null;
      },
    );
    for (const address of [null, "a.md", "a.md", "b.md", null, "a.md"]) await draw({ address });
    expect(fake.sent).toEqual(
      ["a.md", "b.md", "a.md"].map((address, i) => ({
        type: "act",
        path: "/v1/notebook-opened",
        body: { address },
        key: `key-${i + 1}`,
      })),
    );
  });
});
