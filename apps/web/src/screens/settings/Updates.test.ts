// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { ToastsProvider } from "../../shell/toasts.tsx";
import { refused } from "../../subjects/programs.fixture.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import type { Looking, Update } from "../../subjects/updates.ts";
import { update, updatesBody } from "../../subjects/updates.fixture.ts";
import { Updates } from "./Updates.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** The part over a daemon that looks as `looking` says, and answers an action with `answer`. */
async function open(looking: Looking, newer: Update | null = null, answer = (): unknown => ({})) {
  const fake = fakeSubjects(answer, () => ({ body: updatesBody(newer, looking) }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const page = createElement(ToastsProvider, null, createElement(Updates));
  act(() => root.render(createElement(fake.Provide, null, page)));
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
  const isNow = (now: Looking) =>
    act(() => fake.view(fake.subOf("updates"), updatesBody(newer, now)));
  const posts = () => fake.sent.flatMap((s) => (s.type === "act" ? [[s.path, s.body]] : []));
  return { isNow, posts };
}

const toggle = () => document.querySelector<HTMLInputElement>("[role=switch]");
const press = () => act(async () => toggle()?.click());
const problem = () => document.querySelector("[role=alert]")?.textContent;

describe("the part of Settings on updates", () => {
  it("isn't there where Bazhen never looks", async () => {
    await open("never");
    expect(document.querySelector("section")).toBeNull();
  });

  it("asks for what the switch is pressed to, and draws only what the daemon says", async () => {
    const { isNow, posts } = await open("on");
    await press();
    const seen = [toggle()?.checked];
    isNow("off");
    seen.push(toggle()?.checked);
    await press();
    expect([seen, posts()]).toEqual([
      [true, false],
      [
        ["/v1/updates/look", { on: false }],
        ["/v1/updates/look", { on: true }],
      ],
    ]);
  });

  it("says that a refused press changed nothing, and that a lost answer leaves it unknown", async () => {
    await open("on", null, () => Promise.reject(refused("forbidden", "Not from here.")));
    await press();
    const seen = [problem()];
    for (const root of roots.splice(0)) act(() => root.unmount());
    await open("on", null, () => Promise.reject(new Error("lost")));
    await press();
    seen.push(problem());
    expect(seen).toEqual([
      expect.stringMatching(/^This is still on: /),
      expect.stringMatching(/^It isn't known whether this went off: /),
    ]);
  });

  it("names the newer version, also once its line is closed", async () => {
    await open("on", update({ closed: true }));
    expect(document.querySelector("section > p")?.textContent).toBe(
      "Bazhen 0.3 is here. What's new",
    );
  });
});
