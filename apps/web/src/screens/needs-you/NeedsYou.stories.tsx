import type { ReactNode } from "react";
import { ShownOnce, Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { BeginningContext } from "../../shell/beginning.ts";
import { NewProjectContext } from "../../shell/new-project.ts";
import type { Serve } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { NeedsYouScreen } from "./NeedsYou.tsx";
import { NOTICE, NO_MORE, agentOf, needRow, needsBody } from "./needs.fixture.ts";

export default { title: "Needs you", component: NeedsYouScreen } satisfies StoryMeta;

const NOW = Date.parse("2026-12-20T10:05:00Z");

/** What needs the person, in the daemon's order: what holds an agent up, then failures, then the rest. */
const OPEN = [
  needRow("approval", {
    actions: ["allow", "deny"],
    summary: "pnpm db:migrate --env staging",
    detail: {
      command: "pnpm db:migrate --env staging",
      cut: [],
      cwd: "/home/dev/api",
      files: null,
      path: null,
      tool: "Bash",
      ...NO_MORE,
      says: "Run the migration against staging",
      titled: true,
    },
    openedAt: "2026-12-20T10:03:00Z",
  }),
  needRow("question", {
    kind: "question",
    label: "Question",
    ...agentOf("reviewer", "bazhen"),
    actions: ["reply"],
    summary: "Which branch should I rebase onto, main or release/2.4?",
    openedAt: "2026-12-20T09:48:00Z",
  }),
  needRow("terminal", {
    ...agentOf("docs", "docs"),
    summary: "Edit README.md",
    answersInTerminal: true,
    agentPlace: "here",
    openedAt: "2026-12-20T08:30:00Z",
  }),
  needRow("undelivered", {
    kind: "undeliverable",
    label: "Not delivered",
    tone: "danger",
    actions: ["reply", "resend", "dismiss"],
    summary: "Pause after the tests pass",
    openedAt: "2026-12-19T16:00:00Z",
  }),
  needRow("confirmed", {
    ...NOTICE,
    kind: "program_confirmed",
    label: "Program confirmed",
    tone: "caution",
    actions: ["dismiss"],
    summary: "The program notify was confirmed on a paired device: Pixel",
    openedAt: "2026-12-20T10:04:30Z",
  }),
];

const CLOSED = [
  needRow("allowed", {
    tone: "neutral",
    summary: "Install the new lint rules",
    closeText: "answered here",
    closedAt: "2026-12-20T09:40:00Z",
  }),
  needRow("dismissed", {
    ...NOTICE,
    kind: "program_confirmed",
    label: "Program confirmed",
    tone: "neutral",
    summary: "The program notify was confirmed on a paired device: Pixel",
    closeText: "dismissed on this machine",
    closedAt: "2026-12-20T09:10:00Z",
    reopenable: true,
  }),
  needRow("replied", {
    kind: "question",
    label: "Question",
    tone: "neutral",
    ...agentOf("reviewer", "bazhen"),
    summary: "Should the retry wait double each time?",
    closeText: "replied",
    closedAt: "2026-12-20T08:55:00Z",
  }),
];

/** The open rows, and as many of the closed as the view asks for. */
const serveOpen: Serve = ({ args }) => ({
  body: needsBody(OPEN, CLOSED.slice(0, Number(args["closed"] ?? 0)), CLOSED.length),
});

/** Before the view's first answer, once the skeleton has shown; notify not yet asked. */
export const Loading = () => (
  <FakeApp permission="default">
    <ShownOnce selector='[role="status"]'>
      <NeedsYouScreen now={NOW} />
    </ShownOnce>
  </FakeApp>
);

/** Nothing open or closed; notify not yet asked. */
export const Empty = () => (
  <FakeApp permission="default" serve={() => ({ body: needsBody([]) })}>
    <NeedsYouScreen now={NOW} />
  </FakeApp>
);

/** The morning after: nothing is open, and three requests became no in the night. */
export const RefusedInTheNight = () => (
  <FakeApp
    serve={() => ({
      body: needsBody(
        [],
        [],
        12,
        0,
        [],
        ["2026-12-20T03:10:00Z", "2026-12-20T01:45:00Z", "2026-12-19T23:30:00Z"],
      ),
    })}
  >
    <NeedsYouScreen now={NOW} />
  </FakeApp>
);

/** The daemon can't send the view. */
export const ViewFailed = () => (
  <FakeApp serve={() => ({ gone: "too_large" })}>
    <NeedsYouScreen now={NOW} />
  </FakeApp>
);

const doNothing = () => undefined;

/** Bazhen with no project and no agent: the welcome, in place of the screen's head. */
export const Welcome = () => (
  <FakeApp serve={() => ({ body: needsBody([]) })}>
    <NewProjectContext value={doNothing}>
      <BeginningContext value={{ isEmpty: true, startAgent: doNothing }}>
        <NeedsYouScreen now={NOW} />
      </BeginningContext>
    </NewProjectContext>
  </FakeApp>
);

const NONE_FOUND = { launchers: [], problem: null, noneFound: {} };
const LOOKED = {
  shell: "/bin/zsh",
  capturedAt: "2026-12-20T10:05:00Z",
  kept: 40,
  removed: {},
  refused: [],
  unchanged: [],
};

/** The welcome of a Bazhen that finds no agent program, `looks` what comes of looking again. */
const NoProgram = ({
  read = NONE_FOUND,
  looks = () => LOOKED,
  children,
}: {
  read?: unknown;
  looks?: () => unknown;
  children?: (screen: ReactNode) => ReactNode;
}) => {
  const screen = <NeedsYouScreen now={NOW} />;
  return (
    <FakeApp
      serve={() => ({ body: needsBody([]) })}
      answer={(path) => (path === "/v1/launchers" ? read : looks())}
    >
      <NewProjectContext value={doNothing}>
        <BeginningContext value={{ isEmpty: true, startAgent: doNothing }}>
          {children === undefined ? (
            <ShownOnce selector=".welcome-none">{screen}</ShownOnce>
          ) : (
            children(screen)
          )}
        </BeginningContext>
      </NewProjectContext>
    </FakeApp>
  );
};

/** None of Claude Code, Codex and opencode is on the computer. */
export const WelcomeNoneFound = () => <NoProgram />;

/** The same where the login shell didn't say, as Bazhen started, where programs are. */
export const WelcomeMaybeOne = () => (
  <NoProgram
    read={{
      ...NONE_FOUND,
      noneFound: { unanswered: { shell: "/bin/zsh", why: "it didn't answer within 10 s" } },
    }}
  />
);

/** "Look again" pressed, the login shell yet to answer. */
export const WelcomeLooking = () => (
  <NoProgram looks={() => new Promise(() => undefined)}>
    {(screen) => (
      <Pressed names={["Look again"]} until='[role="progressbar"]'>
        {screen}
      </Pressed>
    )}
  </NoProgram>
);

/** "Look again" pressed, and still none found. */
export const WelcomeStillNone = () => (
  <NoProgram>
    {(screen) => (
      <Pressed names={["Look again"]} until='.welcome-none [role="status"] > p'>
        {screen}
      </Pressed>
    )}
  </NoProgram>
);

/** "Look again" pressed, and the login shell gave no answer. */
export const WelcomeNoAnswer = () => (
  <NoProgram
    looks={() =>
      Promise.reject(
        Object.assign(new Error("unavailable"), {
          problem: {
            code: "unavailable",
            message:
              "your login shell, /bin/zsh, didn't say where to look: it didn't answer within 10 s. " +
              "Nothing changed",
          },
        }),
      )
    }
  >
    {(screen) => (
      <Pressed names={["Look again"]} until='.welcome-none [role="status"] > p'>
        {screen}
      </Pressed>
    )}
  </NoProgram>
);

/** One of each kind of row, with notifications blocked, and closed rows not yet asked for. */
export const Open = () => (
  <FakeApp permission="denied" serve={serveOpen}>
    <NeedsYouScreen now={NOW} />
  </FakeApp>
);

/** The screen as an alert's link to row `id` opens it. The address is the gallery's own. */
const Linked = ({ id }: { id: string }) => (
  <FakeApp permission="denied" serve={serveOpen}>
    <NeedsYouScreen now={NOW} link={id} />
  </FakeApp>
);

/** Opened by an alert's link: the row it names has focus. */
export const OpenedByLink = () => <Linked id="undelivered" />;

/** Opened by an alert's link once the row it names has closed. */
export const LinkedRowClosed = () => <Linked id="answered" />;

/** More open than the view has rows for. */
export const MoreOpen = () => (
  <FakeApp permission="denied" serve={() => ({ body: needsBody(OPEN, [], 0, OPEN.length + 12) })}>
    <NeedsYouScreen now={NOW} />
  </FakeApp>
);

/** "Show closed" pressed: the latest closed rows, under the open ones. */
export const ClosedShown = () => (
  <FakeApp permission="denied" serve={serveOpen}>
    <Pressed names={["Show closed"]}>
      <NeedsYouScreen now={NOW} />
    </Pressed>
  </FakeApp>
);
