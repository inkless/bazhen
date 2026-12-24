// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { type ShellsTheme, useShellsTheme } from "./shells-theme.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const kept = (count: number) => ({
  kept: Array.from({ length: count }, (_, n) => wireId("term", n + 1)),
});

/** The hook over a daemon whose answers, in order, are `answers`; the last one goes on. */
function mount(...answers: (() => unknown)[]) {
  const fake = fakeSubjects(() => (answers.length > 1 ? answers.shift() : answers[0])?.());
  const seen: ShellsTheme[] = [];
  const Probe = () => {
    seen.push(useShellsTheme());
    return null;
  };
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  return {
    problem: () => seen.at(-1)?.problem,
    does: (what: (hook: ShellsTheme) => void) =>
      act(async () => seen.slice(-1).forEach((hook) => what(hook))),
    asked: () => fake.sent.filter((sent) => sent.type === "act"),
  };
}

const post = (theme: string, key: string) => ({
  type: "act",
  path: "/v1/shells/theme",
  body: { theme },
  key,
});

const refused = () =>
  Promise.reject(
    Object.assign(new Error("shut"), {
      problem: { code: "unavailable", message: "The store is shut." },
    }),
  );

describe("useShellsTheme", () => {
  it("asks for the theme chosen, and for nothing at the default", async () => {
    const page = mount(() => kept(0));
    await page.does((hook) => hook.choose("light"));
    await page.does((hook) => hook.choose(null));
    expect([page.asked(), page.problem()]).toEqual([[post("light", "key-1")], null]);
  });

  it.each([
    [1, "1 shell kept its old colors."],
    [2, "2 shells kept their old colors."],
  ])("says how many kept their old colors, for %i", async (count, said) => {
    const page = mount(() => kept(count));
    await page.does((hook) => hook.choose("light"));
    expect(page.problem()).toBe(said);
  });

  it("tries the same theme again under a new key, and says nothing once it is through", async () => {
    const page = mount(
      () => kept(1),
      () => kept(0),
    );
    await page.does((hook) => hook.choose("dark"));
    await page.does((hook) => hook.choose("dark"));
    expect([page.asked(), page.problem()]).toEqual([
      [post("dark", "key-1"), post("dark", "key-2")],
      null,
    ]);
  });

  it("says why when the daemon didn't do it", async () => {
    const page = mount(refused);
    await page.does((hook) => hook.choose("light"));
    expect(page.problem()).toBe(
      "The running shells may have kept their old colors. The store is shut.",
    );
  });

  it("asks one at a time while choices come quickly, and ends with the last", async () => {
    const { promise, resolve } = Promise.withResolvers();
    const page = mount(
      () => promise,
      () => kept(0),
    );
    await page.does((hook) => hook.choose("light"));
    await page.does((hook) => hook.choose("dark"));
    await page.does((hook) => hook.choose("light"));
    await page.does((hook) => hook.choose("dark"));
    const underWay = page.asked().length;
    await page.does(() => resolve(kept(1)));
    expect([underWay, page.asked(), page.problem()]).toEqual([
      1,
      [post("light", "key-1"), post("dark", "key-2")],
      null,
    ]);
  });

  it("forgets what a theme left undone once the default is chosen", async () => {
    const page = mount(() => kept(2));
    await page.does((hook) => hook.choose("light"));
    await page.does((hook) => hook.choose(null));
    expect(page.problem()).toBeNull();
  });
});
