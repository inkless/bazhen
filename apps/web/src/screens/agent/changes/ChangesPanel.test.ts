// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { Quoted } from "../../../subjects/comments.ts";
import { fakeSubjects } from "../../../subjects/subjects.fixture.ts";
import { buttons, clear, draw, press } from "../page.fixture.ts";
import { ChangesPanel, type ChangesPanelProps } from "./ChangesPanel.tsx";
import { LARK, LARK_WEB, changedFile, changesOf, repositoryOf } from "./changes.fixture.ts";
import { AGENT, commented } from "./comments.fixture.ts";

afterEach(clear);

const nothing = () => undefined;

const inApp = (subjects: ReturnType<typeof fakeSubjects>) => (props: ChangesPanelProps) =>
  createElement(subjects.Provide, null, createElement(ChangesPanel, props));

const panel = (over: Partial<ChangesPanelProps> = {}, subjects = fakeSubjects()) =>
  draw(inApp(subjects), {
    agentId: AGENT,
    agent: "@LK-214",
    data: changesOf(LARK),
    failure: null,
    isReading: false,
    isFull: false,
    onReload: nothing,
    onResize: nothing,
    onHide: nothing,
    ...over,
  }).box;

const head = (box: Element) => box.querySelector(".changes-head")?.textContent;
const named = () =>
  buttons().map((button) => button.getAttribute("aria-label") ?? button.textContent);
const files = (box: Element) =>
  [...box.querySelectorAll(".changes-files-one")].map((file) => [
    file.querySelector(".changes-files-name")?.textContent,
    file.getAttribute("aria-current"),
  ]);

/** The first line of `path` in the repository at `repository`. */
const lineOf = (path: string, repository = LARK.folder): Quoted => ({
  repository,
  path,
  first: { side: "additions", line: 1 },
  last: { side: "additions", line: 1 },
  quote: ["+gone"],
  before: [],
  after: [],
  alike: { nth: 0, of: 1 },
});

/** Subjects where the agent has a comment on each of `at`. */
const withComments = (...at: Quoted[]) => commented(at.map((one) => [one, "Why?"]));

const bar = (box: Element) => box.querySelector(".changes-bar")?.textContent;

describe("ChangesPanel", () => {
  it.each([
    [[], undefined],
    [[lineOf("docs/merging.md")], "1 comment"],
    [[lineOf("docs/merging.md"), lineOf("gone.md")], "2 comments"],
  ])("counts the agent's comments under its changes: %#", (at, words) => {
    expect(bar(panel({}, withComments(...at)))).toBe(words);
  });

  it("counts no other agent's comments", () => {
    expect(bar(panel({ agentId: "b" }, withComments(lineOf("docs/merging.md"))))).toBeUndefined();
  });

  it("still lists a file with comments that is no longer changed, and doesn't count it", () => {
    const box = panel({ isFull: true }, withComments(lineOf("src/gone.ts")));
    expect([files(box).at(-1), head(box)]).toEqual([
      ["gone.ts", null],
      expect.stringContaining("3 files"),
    ]);
  });

  it("takes comments along to the new path of a file that was renamed", () => {
    const data = changesOf(repositoryOf("lark", [{ ...changedFile("new.ts"), from: "old.ts" }]));
    const box = panel({ data, isFull: true }, withComments(lineOf("old.ts", LARK.folder)));
    expect([files(box), bar(box)]).toEqual([[["new.ts", "true"]], "1 comment"]);
  });

  it("counts the files and their lines, over every repository", () => {
    expect(head(panel({ data: changesOf(LARK, LARK_WEB) }))).toContain(
      "4 files +16 lines added −6 lines removed",
    );
  });

  it("asks for a reload, for its other size and to be hidden", () => {
    const asked: string[] = [];
    panel({
      onReload: () => asked.push("reload"),
      onResize: () => asked.push("resize"),
      onHide: () => asked.push("hide"),
    });
    press("Reload");
    press("Full size");
    press("Hide Changes");
    expect(asked).toEqual(["reload", "resize", "hide"]);
  });

  it("offers the terminal's half back once it has the whole room", () => {
    panel({ isFull: true });
    expect(named()).toContain("Back to its size");
  });

  it.each([
    ["a tab", { onResize: undefined, onHide: undefined }, ["Reload"]],
    ["empty", { data: changesOf(repositoryOf("lark", [])) }, ["Reload", "Hide Changes"]],
  ])("has no other size while it is %s", (_, over, buttonsLeft) => {
    panel(over);
    expect(named()).toEqual(buttonsLeft);
  });

  it("lists the files only where it has the whole room, the first being read", () => {
    const [full, half, tab] = [
      files(panel({ isFull: true })),
      files(panel()),
      files(panel({ isFull: true, onHide: undefined })),
    ];
    expect([full, half, tab]).toEqual([
      [
        ["step.rs", "true"],
        ["step.rs", null],
        ["merging.md", null],
      ],
      [],
      [],
    ]);
  });

  it.each([
    [changesOf(repositoryOf("lark", [])), "Nothing changed yet"],
    [changesOf(), "Not in a git repository"],
  ])("says why there is no file", (data, title) => {
    expect(panel({ data }).querySelector(".empty-state-title")?.textContent).toBe(title);
  });

  it("says which repository can't be read, beside the files of the others", () => {
    const failed = repositoryOf("lark-web", [], { failed: "it is gone" });
    const box = panel({ data: changesOf(LARK, failed), isFull: true });
    expect([box.querySelector("[role=alert]")?.textContent, files(box)]).toEqual([
      "Couldn't read what changed in lark-web: it is gone",
      expect.objectContaining({ length: 3 }),
    ]);
  });

  it("keeps what was read under why it can't be read again", () => {
    const box = panel({ failure: "The daemon can't be reached.", isFull: true });
    expect([box.querySelector("[role=alert]")?.textContent, files(box)]).toEqual([
      "Couldn't read what changed: The daemon can't be reached.",
      expect.objectContaining({ length: 3 }),
    ]);
  });

  it("draws the files' lines once the code that does has loaded", async () => {
    const box = panel();
    const before = box.querySelector(".changes-code");
    await act(async () => {
      await import("./ChangesCode.tsx");
    });
    expect([before, box.querySelector(".changes-code") !== null]).toEqual([null, true]);
  });
});
