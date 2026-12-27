// @vitest-environment happy-dom
import { ToldPart } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { type Answer, useAnswer } from "./answer.ts";
import { StoresContext } from "./hooks.ts";
import { fakeStores } from "./stores.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));
const said = (text: string): ToldPart => ({ of: "whole", text });

/** A page that reads a path as `answer` says, and what it has of it. */
function reader(answer: (path: string) => unknown) {
  const fake = fakeStores(answer);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const shown = new Set<() => void>();
  const onShown = (listener: () => void) => {
    shown.add(listener);
    return () => void shown.delete(listener);
  };
  const has: { read?: Answer<ToldPart> } = {};
  function Page({ path }: { path: string }) {
    has.read = useAnswer(path, ToldPart, onShown).read;
    return null;
  }
  const open = async (path: string) => {
    act(() =>
      root.render(
        createElement(StoresContext, { value: fake.stores }, createElement(Page, { path })),
      ),
    );
    const first = has.read?.status;
    await settle();
    return first;
  };
  const show = async () => {
    act(() => shown.forEach((listener) => listener()));
    await settle();
  };
  return { has, open, show };
}

describe("useAnswer", () => {
  it("starts over for another path, and never shows the last one's answer there", async () => {
    const { has, open } = reader((path) => said(path));
    const first = [await open("/a"), has.read];
    expect([first, await open("/b"), has.read]).toEqual([
      ["reading", { status: "ready", answer: said("/a") }],
      "reading",
      { status: "ready", answer: said("/b") },
    ]);
  });

  it("drops an answer that comes once another path is read", async () => {
    const slow = Promise.withResolvers<ToldPart>();
    const answers: Record<string, unknown> = { "/a": slow.promise, "/b": said("b") };
    const { has, open } = reader((path) => answers[path]);
    await open("/a");
    await open("/b");
    slow.resolve(said("a"));
    await settle();
    expect(has.read).toEqual({ status: "ready", answer: said("b") });
  });

  it("reads again as the page is shown, and keeps what it had where that fails", async () => {
    const answers: (() => unknown)[] = [
      () => said("one"),
      () => said("two"),
      () => Promise.reject(new Error("no")),
    ];
    const { has, open, show } = reader(() => answers.shift()?.());
    await open("/a");
    const seen = [has.read];
    await show();
    seen.push(has.read);
    await show();
    seen.push(has.read);
    expect([seen, answers.length]).toEqual([
      ["one", "two", "two"].map((text) => ({ status: "ready", answer: said(text) })),
      0,
    ]);
  });
});
