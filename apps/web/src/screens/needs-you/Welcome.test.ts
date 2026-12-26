// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { BeginningContext } from "../../shell/beginning.ts";
import { NewProjectContext } from "../../shell/new-project.ts";
import { NeedsYouScreen } from "./NeedsYou.tsx";
import { mounted, needRow, needsBody } from "./needs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

/** Needs you in a shell that says `isEmpty`, once the daemon has answered with `body`. */
function needsYou(isEmpty: boolean | undefined, body = needsBody([])) {
  const page = mount();
  const pressed: string[] = [];
  const beginning = { isEmpty, startAgent: () => pressed.push("start") };
  page.render(
    createElement(
      NewProjectContext,
      { value: () => pressed.push("project") },
      createElement(BeginningContext, { value: beginning }, createElement(NeedsYouScreen, {})),
    ),
  );
  const [sub = -1] = page.fake.sent.flatMap((s) =>
    s.type === "open" && s.view === "needs_you" ? [s.sub] : [],
  );
  act(() => page.fake.view(sub, body));
  const text = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent?.trim());
  /** What the screen's region is named by. */
  const name = () => {
    const label = page.element.querySelector("section")?.getAttribute("aria-labelledby");
    return document.getElementById(label ?? "")?.textContent;
  };
  return { ...page, pressed, text, name };
}

describe("the welcome", () => {
  it("stands in place of Needs you while Bazhen is empty, naming the screen", () => {
    const { name, text } = needsYou(true);
    expect([text("h1"), name(), text(".empty-state-title")]).toEqual([
      ["Welcome to Bazhen"],
      "Welcome to Bazhen",
      [],
    ]);
  });

  it("starts an agent first and makes a project second", () => {
    const { element, pressed, text } = needsYou(true);
    for (const button of element.querySelectorAll("button")) act(() => button.click());
    expect([text("button"), pressed]).toEqual([
      ["Start an agent", "New project"],
      ["start", "project"],
    ]);
  });

  it("gives way to an agent or a project", () => {
    const { text } = needsYou(false);
    expect([text("h1"), text(".empty-state-title")]).toEqual([
      ["Needs you"],
      ["Nothing needs you."],
    ]);
  });

  it("gives way to what needs the person", () => {
    const { text } = needsYou(true, needsBody([needRow("a")]));
    expect([text("h1"), text("[data-need]")]).toEqual([["Needs you"], [expect.any(String)]]);
  });

  it("says neither that nothing needs you nor welcome until it is known which", () => {
    const { text } = needsYou(undefined);
    expect([text("h1"), text(".empty-state-title")]).toEqual([["Needs you"], []]);
  });

  it("keeps the way to what has closed", () => {
    const { text } = needsYou(true, needsBody([], [], 3));
    expect([text("h1"), text(".needs-you-closed button")]).toEqual([
      ["Welcome to Bazhen"],
      ["Show closed"],
    ]);
  });
});
