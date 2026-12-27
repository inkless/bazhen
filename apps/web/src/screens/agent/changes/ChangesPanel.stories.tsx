import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useEffect, useState } from "react";
import { fakeSubjects } from "../../../subjects/subjects.fixture.ts";
import { diffLines } from "./diff-lines.ts";
import { ChangesPanel, type ChangesPanelProps } from "./ChangesPanel.tsx";
import { LARK, LARK_WEB, RECOLOURED, UNSHOWN, changesOf, repositoryOf } from "./changes.fixture.ts";
import { AGENT, SENT_TO, commented, inApp, linesAt, unstored } from "./comments.fixture.ts";

export default { title: "Changes", component: ChangesPanel } satisfies StoryMeta;

const nothing = () => undefined;

type Came = Parameters<ReturnType<typeof fakeSubjects>["stores"]["sends"]["end"]>[1];

/** The panel, whose Expand and Restore work, `width` wide at first, over `subjects`. */
function Panel({
  width = 560,
  isTab = false,
  subjects = fakeSubjects,
  came,
  ...over
}: Partial<ChangesPanelProps> & {
  width?: number;
  isTab?: boolean;
  subjects?: () => ReturnType<typeof fakeSubjects>;
  /** What came of a send while the panel was there. */
  came?: Came;
}) {
  const [made] = useState(() => subjects());
  useEffect(() => {
    if (came !== undefined) made.stores.sends.end(AGENT, came);
  }, [made, came]);
  const [isFull, setFull] = useState(over.isFull ?? false);
  return (
    <div style={{ display: "flex", height: 520, maxWidth: isFull ? 1100 : width }}>
      {inApp(
        made,
        <ChangesPanel
          {...SENT_TO}
          data={changesOf(LARK)}
          failure={null}
          isReading={false}
          onReload={nothing}
          onHide={isTab ? undefined : nothing}
          onResize={isTab ? undefined : () => setFull((on) => !on)}
          {...over}
          isFull={isFull}
        />,
      )}
    </div>
  );
}

/** Beside the agent's terminal: the files one under another. */
export const Half = () => <Panel />;

/** In the terminal's place, with its files listed. */
export const Full = () => <Panel isFull />;

/** An agent in a folder of several repositories: each is named over its files. */
export const TwoRepositories = () => <Panel data={changesOf(LARK, LARK_WEB)} isFull />;

/** A lock file, one too large, one that isn't text, one renamed and one deleted. */
export const NotShown = () => <Panel data={changesOf(UNSHOWN)} />;

/** A word of each colour that code has, changed: each is read on the strongest colours a line has. */
export const EveryColour = () => <Panel data={changesOf(RECOLOURED)} />;

/** The same words on the lines a comment is being written on. */
export const EveryColourPicked = () => {
  const lines = RECOLOURED.files.flatMap(({ text }) => diffLines(text ?? ""));
  return (
    <Panel
      data={changesOf(RECOLOURED)}
      subjects={() =>
        commented([], [linesAt(RECOLOURED, "src/client/retry.ts", 0, lines.length - 1), ""])
      }
    />
  );
};

/** On a phone, as a tab, which has the name. */
export const AsATab = () => <Panel width={390} isTab />;

/** An agent that has changed nothing yet. */
export const Nothing = () => <Panel data={changesOf(repositoryOf("lark", []))} />;

/** An agent in a folder git doesn't keep. */
export const NoRepository = () => <Panel data={changesOf()} />;

/** Still being read for the first time. */
export const Loading = () => <Panel data={null} isReading />;

/** One of the repositories can't be read. */
export const OneUnread = () => (
  <Panel
    data={changesOf(LARK, repositoryOf("lark-web", [], { failed: "git took longer than 10 s." }))}
  />
);

const STEP = "crates/merge/src/step.rs";
const WHY = "Why is no base a failure? The first merge of a new branch has none.";

/** A comment half written, on two lines. */
export const Writing = () => (
  <Panel subjects={() => commented([], [linesAt(LARK, STEP, 3, 4), "Keep the old name for"])} />
);

/** Comments that wait, one of several lines, and a field just opened under another line. */
export const Commented = () => (
  <Panel
    subjects={() =>
      commented(
        [
          [linesAt(LARK, STEP, 3, 4), WHY],
          [linesAt(LARK, STEP, 9), "Two things:\n- name the sides\n- say what whitespace does"],
        ],
        [linesAt(LARK, STEP, 6), ""],
      )
    }
  />
);

/** A phone that has no room to store what is written. */
export const NotStored = () => (
  <Panel
    width={390}
    isTab
    subjects={() => unstored(commented([[linesAt(LARK, STEP, 3, 4), WHY]]))}
  />
);

/** As a phone's tab, with a comment that waits. */
export const CommentedAsATab = () => (
  <Panel width={390} isTab subjects={() => commented([[linesAt(LARK, STEP, 3, 4), WHY]])} />
);

/** Comments whose lines are gone, in a file still changed and in one no longer so. */
export const LinesGone = () => (
  <Panel
    data={changesOf(LARK_WEB)}
    subjects={() => {
      const [file] = LARK_WEB.files;
      const at = linesAt(LARK, STEP, 0, 4);
      return commented([
        [{ ...at, repository: LARK_WEB.folder, path: file?.path ?? "" }, WHY],
        [{ ...at, repository: LARK_WEB.folder, path: "src/gone.ts" }, "Is this still needed?"],
      ]);
    }}
  />
);

const both = () =>
  commented([
    [linesAt(LARK, STEP, 3, 4), WHY],
    [linesAt(LARK, STEP, 9), "Name the sides."],
  ]);

/** The agent waits for an answer, which comments aren't. */
export const AgentAsks = () => (
  <Panel subjects={both} agent={{ ...SENT_TO.agent, activity: "waiting_input" }} />
);

/** Comments on their way. */
export const Sending = () => (
  <Panel
    subjects={() => {
      const subjects = both();
      subjects.stores.sends.begin(AGENT);
      return subjects;
    }}
  />
);

const SENT: Came = { status: "sent", count: 3, at: new Date(2026, 6, 14, 10, 5).getTime() };

/** Comments that have just been sent. */
export const JustSent = () => <Panel came={SENT} />;

const UNSURE: Came = { status: "unsure" };

/** On a phone, comments that may not have reached an agent with a long name. */
export const MayNotHaveArrived = () => (
  <Panel
    width={390}
    isTab
    subjects={both}
    came={UNSURE}
    agent={{ ...SENT_TO.agent, label: "@LK-214-merge-reads-the-base-once-and-names-it" }}
  />
);
