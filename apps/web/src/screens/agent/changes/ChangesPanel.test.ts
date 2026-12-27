// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { Quoted } from "../../../subjects/comments.ts";
import { fakeSubjects, wireId } from "../../../subjects/subjects.fixture.ts";
import { fakeStreams } from "../../../terminal/terminal.fixture.ts";
import { buttons, clear, draw, press } from "../page.fixture.ts";
import { ChangesPanel, type ChangesPanelProps } from "./ChangesPanel.tsx";
import { LARK, LARK_WEB, changedFile, changesOf, repositoryOf } from "./changes.fixture.ts";
import { AGENT, SENT_TO, type Streams, commented, inApp } from "./comments.fixture.ts";

afterEach(clear);

const nothing = () => undefined;

const shownIn =
  (subjects: ReturnType<typeof fakeSubjects>, streams?: Streams) => (props: ChangesPanelProps) =>
    inApp(subjects, createElement(ChangesPanel, props), streams);

/** Streams whose every wait is over at once. */
const IMPATIENT: Streams = {
  ...fakeStreams({ screen: "" }),
  setTimeout: (run) => window.setTimeout(run, 0),
};

const PANEL: ChangesPanelProps = {
  ...SENT_TO,
  data: changesOf(LARK),
  failure: null,
  isReading: false,
  isFull: false,
  onReload: nothing,
  onResize: nothing,
  onHide: nothing,
};

const panel = (
  over: Partial<ChangesPanelProps> = {},
  subjects = fakeSubjects(),
  streams?: Streams,
) => draw(shownIn(subjects, streams), { ...PANEL, ...over }).box;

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

const bar = (box: Element) => box.querySelector(".changes-bar-said")?.textContent;

/** What the panel posted, in order. */
const posts = (subjects: ReturnType<typeof fakeSubjects>) =>
  subjects.sent.flatMap((sent) => (sent.type === "act" ? [Object(sent.body).body] : []));
const settled = () => act(async () => new Promise((resolve) => void setTimeout(resolve, 5)));
const sendButton = () => buttons().find((button) => button.textContent === "Send to agent @LK-214");

const TAKEN = { messageId: wireId("msg", 1), eventIds: [] };

/** `withComments`, whose daemon answers what `answer` says. */
const taking = (answer: () => unknown, ...at: Quoted[]) =>
  commented(
    at.map((one) => [one, "Why?"]),
    undefined,
    answer,
  );

/** The panel in a phone's room: a send puts the terminal in its place. */
const Room = () => {
  const [isShown, show] = useState(true);
  const sentTo = { ...SENT_TO, onTerminal: () => show(false) };
  return isShown ? createElement(ChangesPanel, { ...PANEL, ...sentTo }) : null;
};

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

describe("Send", () => {
  it("sends every comment as one message, says so, and gives the terminal the keyboard", async () => {
    const subjects = taking(() => TAKEN, lineOf("docs/merging.md"), lineOf("gone.md"));
    const asked: string[] = [];
    const box = panel({ onTerminal: () => asked.push("terminal") }, subjects);
    press("Send to agent @LK-214");
    await settled();
    expect([posts(subjects), asked, bar(box), sendButton()]).toEqual([
      [expect.stringMatching(/docs\/merging\.md, line 1\n[^]*gone\.md, line 1\n/)],
      ["terminal"],
      expect.stringMatching(/^2 comments sent at /),
      undefined,
    ]);
  });

  it("says nothing more of it once there is another comment, or the panel is opened again", async () => {
    const subjects = taking(() => TAKEN, lineOf("gone.md"));
    const box = panel({}, subjects);
    press("Send to agent @LK-214");
    await settled();
    const again = bar(panel({}, subjects));
    act(() => subjects.stores.comments.open(AGENT, lineOf("gone.md")));
    act(() => subjects.stores.comments.write(AGENT, "And this?"));
    act(() => subjects.stores.comments.add(AGENT));
    act(() => subjects.stores.comments.remove(AGENT, 1));
    expect([again, bar(box)]).toEqual([undefined, undefined]);
  });

  it("says nothing of a send any more once its comment is followed by one taken out", async () => {
    const subjects = taking(() => TAKEN, lineOf("gone.md"));
    const box = panel({}, subjects);
    press("Send to agent @LK-214");
    await settled();
    act(() => subjects.stores.comments.open(AGENT, lineOf("gone.md")));
    act(() => subjects.stores.comments.write(AGENT, "And this?"));
    act(() => subjects.stores.comments.add(AGENT));
    act(() => subjects.stores.comments.remove(AGENT, 1));
    expect(bar(box)).toBeUndefined();
  });

  it("keeps the comments and says why, where the daemon refuses them", async () => {
    const subjects = taking(() => {
      throw new Error("no daemon");
    }, lineOf("gone.md"));
    const box = panel({}, subjects);
    press("Send to agent @LK-214");
    await settled();
    const again = panel({}, subjects);
    expect([bar(box), bar(again), document.querySelector(".toasts > *")]).toEqual([
      "1 commentYour comments may not have arrived.",
      "1 commentYour comments may not have arrived.",
      null,
    ]);
  });

  it("says first that comments may be in the prompt, even while the agent asks", () => {
    const subjects = withComments(lineOf("gone.md"));
    subjects.stores.sends.end(AGENT, { status: "unsure" });
    const agent = { ...SENT_TO.agent, activity: "waiting_input" as const };
    expect(bar(panel({ agent }, subjects))).toMatch(/look there first\.$/);
  });

  it("is off while the agent waits for an answer, and says so", () => {
    const agent = { ...SENT_TO.agent, activity: "needs_approval" as const };
    const box = panel({ agent }, withComments(lineOf("gone.md")));
    expect([bar(box), sendButton()?.hasAttribute("disabled")]).toEqual([
      "1 commentagent @LK-214 waits for your answer in its terminal first",
      true,
    ]);
  });

  it("sends a comment being changed as it is in the field, and leaves a new one there", async () => {
    const subjects = taking(() => TAKEN, lineOf("gone.md"));
    const { comments } = subjects.stores;
    comments.edit(AGENT, 1);
    comments.write(AGENT, "Why not?");
    panel({}, subjects);
    press("Send to agent @LK-214");
    await settled();
    const { comments: left, draft } = comments.of(AGENT);
    comments.open(AGENT, lineOf("gone.md"));
    comments.write(AGENT, "One");
    comments.open(AGENT, lineOf("gone.md"));
    act(() => comments.write(AGENT, "Two"));
    press("Send to agent @LK-214");
    await settled();
    expect([left, draft, posts(subjects), comments.of(AGENT).draft?.text]).toEqual([
      [],
      null,
      [expect.stringMatching(/\nWhy not\?$/), expect.stringMatching(/\nOne$/)],
      "Two",
    ]);
  });

  it("sends Claude Code nothing where its prompt isn't to be seen, by mail neither", async () => {
    const subjects = taking(() => TAKEN, lineOf("gone.md"));
    const agent = { ...SENT_TO.agent, harness: "claude-code" as const };
    const box = panel({ agent }, subjects, IMPATIENT);
    press("Send to agent @LK-214");
    await settled();
    await expect.poll(() => bar(box)).toContain("isn't at its prompt right now");
    expect([posts(subjects), subjects.stores.comments.of(AGENT).comments.length]).toEqual([[], 1]);
  });

  it("tells of a failure where the panel has gone, as on a phone", async () => {
    const subjects = taking(() => {
      throw new Error("no daemon");
    }, lineOf("gone.md"));
    const { box } = draw(() => inApp(subjects, createElement(Room)), {});
    press("Send to agent @LK-214");
    await settled();
    expect([bar(box), document.querySelector(".toasts")?.textContent]).toEqual([
      undefined,
      expect.stringContaining("Your comments may not have arrived."),
    ]);
  });
});
