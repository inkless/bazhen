import { Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { ReactNode } from "react";
import { FakeApp, type FakeAppProps } from "../app.fixture.tsx";
import { Programs } from "./Programs.tsx";
import {
  ASKED,
  CONFIRMATION,
  changeRow,
  listRow,
  programRow,
  programsBody,
} from "../../subjects/programs.fixture.ts";

export default { title: "Programs", component: Programs } satisfies StoryMeta;

/** The section at the width Settings gives it, over a daemon that serves `body`. */
function Served({
  body,
  answer,
  children = <Programs />,
}: {
  body: ReturnType<typeof programsBody>;
  answer?: NonNullable<FakeAppProps["answer"]>;
  children?: ReactNode;
}) {
  return (
    <FakeApp serve={() => ({ body })} {...(answer === undefined ? {} : { answer })}>
      <ShownOnce selector=".programs">
        <div className="settings-body">{children}</div>
      </ShownOnce>
    </FakeApp>
  );
}

const CONFIRMED = programRow({ state: "confirmed", confirmation: CONFIRMATION });

/** Every state a program can be in, and the latest confirmations. */
export const EveryState = () => (
  <Served
    body={programsBody(
      [
        programRow({ id: "find-machine", file: "~/bin/find-machine", timeLimitSeconds: 30 }),
        CONFIRMED,
        {
          ...CONFIRMED,
          id: "page-me",
          state: "changed",
          changed: ["text", "time_limit"],
          file: "/srv/tools/page-me",
        },
        {
          ...CONFIRMED,
          id: "backup",
          state: "unusable",
          problem: "line 4 holds a character that doesn't show: U+202E",
        },
        programRow({ id: "old-alert", state: "stopped" }),
        { ...CONFIRMED, id: "lamp", state: "unnamed", file: null, timeLimitSeconds: null },
      ],
      [changeRow({ id: "2", name: "old-alert", stopped: true }), changeRow()],
    )}
  />
);

/** The list of who is asked, changed since it was confirmed, above the programs. */
export const WhoIsAsked = () => (
  <Served
    body={programsBody(
      [listRow({ state: "changed", confirmation: CONFIRMATION }), CONFIRMED],
      [changeRow({ name: "answers.toml" })],
      { asked: "You are asked. After 2 hours the answer is no." },
    )}
  />
);

/** Who is asked with no file: what holds, and which file changes it. */
export const NoList = () => <Served body={programsBody([], [], { asked: ASKED })} />;

/** A list that can't be used, by its key. */
export const WrongList = () => (
  <Served
    body={programsBody(
      [
        listRow({
          state: "unusable",
          problem: 'permissions.ask[0]: only "me", "me for 30m" and "no" can be listed yet',
        }),
      ],
      [],
      { asked: ASKED },
    )}
  />
);

/** A path drawn letter by letter as config.toml holds it: two spaces, and right-to-left letters. */
export const RightToLeft = () => (
  <Served body={programsBody([{ ...CONFIRMED, file: "~/\u05d0  /1/2/\u05d1" }])} />
);

/** The text held as confirmed was altered in the database, so it waits to be confirmed again. */
export const Altered = () => (
  <Served
    body={programsBody([
      { ...CONFIRMED, altered: true },
      { ...CONFIRMED, id: "lamp", state: "unnamed", altered: true },
    ])}
  />
);

/** The table itself can't be read. */
export const TableProblem = () => (
  <Served body={programsBody([], [], { problem: "programs isn't a table" })} />
);

/** A try that failed: how it ended, and what it printed. */
export const Tried = () => (
  <Served
    body={programsBody([CONFIRMED])}
    answer={() => ({
      exitCode: 3,
      problem: null,
      stdout: "looking for a display\n",
      stderr: "notify-send: no notification service answered\n",
    })}
  >
    <Pressed names={["Try, notify"]} until=".program-output">
      <Programs />
    </Pressed>
  </Served>
);

/** A browser let in without pairing can only read them, and is asked to pair. */
export const Unpaired = () => (
  <Served
    body={programsBody([programRow({ id: "find-machine" }), CONFIRMED], [], { mayAct: false })}
  />
);

const SCRIPT = programRow({
  id: "approver",
  state: "confirmed",
  file: "~/bin/approver",
  timeLimitSeconds: 60,
  confirmation: CONFIRMATION,
});

interface ApproverProps {
  readonly on: boolean;
  readonly confirmed?: boolean;
  readonly paired?: boolean;
}

/** The approver's switch over its script, or over one that was stopped. */
function Approver({ on, confirmed = true, paired = true }: ApproverProps) {
  const script = confirmed ? SCRIPT : { ...SCRIPT, state: "stopped" as const, confirmation: null };
  const changes = [changeRow({ id: "1", name: "approver" })];
  const programs = programsBody(
    [script, CONFIRMED],
    confirmed ? changes : [changeRow({ id: "2", name: "approver", stopped: true }), ...changes],
    { asked: ASKED, mayAct: paired },
  );
  const needs = {
    fields: {
      closedCount: 0,
      openCount: 0,
      openings: [],
      unansweredAt: [],
      approverOn: on,
      approverConfirmed: confirmed,
    },
    lists: { open: [], closed: [] },
  };
  return (
    <FakeApp serve={({ view }) => ({ body: view === "programs" ? programs : needs })}>
      <ShownOnce selector="[aria-label=Approver]">
        <div className="settings-body">
          <Programs />
        </div>
      </ShownOnce>
    </FakeApp>
  );
}

export const ApproverOff = () => <Approver on={false} />;

export const ApproverOn = () => <Approver on />;

/** On, but its script was stopped. */
export const ApproverOnWithNoScript = () => <Approver on confirmed={false} />;

/** On, in a browser that can only turn it off. */
export const ApproverOnUnpaired = () => <Approver on paired={false} />;

/** Off, in a browser that can't turn it on. */
export const ApproverOffUnpaired = () => <Approver on={false} paired={false} />;
