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

/** Needs you in a shell that says `isEmpty`, once the daemon has answered with `body`, and each
 * request with what `answer` makes of its path. */
function needsYou(
  isEmpty: boolean | undefined,
  body = needsBody([]),
  answer?: (path: string) => unknown,
) {
  const page = mount(answer);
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
    expect([text("h1"), name(), text(".mark-page-title")]).toEqual([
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
    expect([text("h1"), text(".mark-page-title")]).toEqual([["Needs you"], ["Nothing needs you."]]);
  });

  it("gives way to what needs the person", () => {
    const { text } = needsYou(true, needsBody([needRow("a")]));
    expect([text("h1"), text("[data-need]")]).toEqual([["Needs you"], [expect.any(String)]]);
  });

  it("says neither that nothing needs you nor welcome until it is known which", () => {
    const { text } = needsYou(undefined);
    expect([text("h1"), text(".mark-page-title")]).toEqual([["Needs you"], []]);
  });

  it("keeps the way to what has closed", () => {
    const { text } = needsYou(true, needsBody([], [], 3));
    expect([text("h1"), text(".needs-you-closed button")]).toEqual([
      ["Welcome to Bazhen"],
      ["Show closed"],
    ]);
  });
});

const NEED_ONE = "You need Claude Code, Codex or opencode on the computer Bazhen runs on.";
const FOUND = { launchers: [], problem: null };
const NONE = { ...FOUND, noneFound: {} };
const LOOKED = {
  shell: "/bin/zsh",
  capturedAt: "t",
  kept: 1,
  removed: {},
  refused: [],
  unchanged: [],
};

/** The welcome of a Bazhen that answers each reading of the launchers with the next of `readings`,
 * and Look again with what it found. `says` is whether it needs one, and whether none is found. */
async function welcome(readings: unknown[]) {
  const page = needsYou(true, needsBody([]), (path) =>
    path === "/v1/launchers" ? readings.shift() : LOOKED,
  );
  await act(async () => {});
  const lookAgain = () =>
    [...page.element.querySelectorAll("button")].find((b) => b.textContent === "Look again");
  const press = () => act(async () => lookAgain()?.click());
  const says = () => [page.text(".welcome-note").includes(NEED_ONE), lookAgain() !== undefined];
  return { press, says };
}

describe("the welcome where Bazhen finds no agent program", () => {
  it("says that none is found in place of what is needed, until Bazhen, looking again, finds one", async () => {
    const { says, press } = await welcome([NONE, NONE, FOUND]);
    const before = says();
    await press();
    const still = says();
    await press();
    expect([before, still, says()]).toEqual([
      [false, true],
      [false, true],
      [true, false],
    ]);
  });
});

describe("the welcome where one is found, or that isn't known", () => {
  it.each([
    ["one is found, or the daemon can't know, or is older than the page", FOUND],
    ["the launchers can't be read", null],
  ])("says what it always has where %s", async (_, reading) => {
    const { says } = await welcome([reading]);
    expect(says()).toEqual([true, false]);
  });
});
