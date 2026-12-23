import type { NeedRow } from "@bazhen/protocol/web";
import { Overlaid, Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { ClosedRowView, NeedRowView } from "./NeedRowView.tsx";
import { DEVICE, NOTICE, agentOf, answered, needRow } from "./needs.fixture.ts";
import "./needs-you.css";

export default { title: "Need row", component: NeedRowView } satisfies StoryMeta;

const NOW = Date.parse("2026-12-20T10:05:00Z");

/** No story moves a row. */
const still = () => false;

const bash = (
  command: string,
  cut: NonNullable<NeedRow["detail"]>["cut"] = [],
): NeedRow["detail"] => ({
  command,
  cut,
  cwd: "/home/dev/api",
  path: null,
  tool: "Bash",
});

const ALLOW_OR_DENY = needRow("allow-or-deny", {
  actions: ["allow", "deny"],
  summary: "Run the migration against staging",
  detail: bash("pnpm db:migrate --env staging"),
});

const QUESTION = needRow("question", {
  kind: "question",
  label: "Question",
  ...agentOf("reviewer", "bazhen"),
  actions: ["reply"],
  summary: "Which branch should I rebase onto, main or release/2.4?",
});

/** Rows as the screen lists them, each answering its actions as `answer` says, its task by its id. */
function Rows({
  rows,
  tasks = {},
  answer = answered,
}: {
  rows: NeedRow[];
  tasks?: Readonly<Record<string, string>>;
  answer?: (path: string) => unknown;
}) {
  return (
    <FakeApp answer={answer}>
      <ul className="needs-list">
        {rows.map((row) => (
          <NeedRowView key={row.id} row={row} task={tasks[row.id]} now={NOW} early={still} />
        ))}
      </ul>
    </FakeApp>
  );
}

/**
 * With its command, with the file it acts on (an agent with no name, called by its short id),
 * with neither, and one to answer in the terminal.
 */
export const Approvals = () => (
  <Rows
    rows={[
      ALLOW_OR_DENY,
      needRow("path", {
        actions: ["allow", "deny"],
        agentLabel: "web (3f9a2c)",
        agentShortLabel: "3f9a2c",
        project: "web",
        summary: "Edit a file",
        detail: { command: null, cut: [], cwd: null, path: "apps/web/src/main.tsx", tool: "Edit" },
      }),
      needRow("summary", {
        actions: ["allow", "deny"],
        summary: "Fetch https://registry.npmjs.org/react",
      }),
      needRow("terminal", {
        ...agentOf("docs", "docs"),
        summary: "Edit README.md",
        answersInTerminal: true,
      }),
      needRow("long", {
        actions: ["allow", "deny"],
        summary: `Write ${"apps/web/src/screens/needs-you/".repeat(4)}fixtures.json`,
        detail: bash(
          `node scripts/seed.mjs --rows=${"0123456789abcdef".repeat(12)} --then=verify-everything`,
        ),
      }),
    ]}
  />
);

/** A project at the row's bound, 200 bytes with nowhere to break, beside a named and a nameless agent. */
const LONG_PROJECT = "x".repeat(200);

export const LongProject = () => (
  <Rows
    rows={[
      needRow("named", {
        ...agentOf("api", LONG_PROJECT),
        actions: ["allow", "deny"],
        summary: "Run the migration against staging",
      }),
      needRow("nameless", {
        actions: ["allow", "deny"],
        agentLabel: `${LONG_PROJECT} (3f9a2c)`,
        agentShortLabel: "3f9a2c",
        project: LONG_PROJECT,
        summary: "Edit a file",
      }),
    ]}
  />
);

/** An agent's task after its name, and one with a title at its bound, with nowhere to break. */
export const Tasks = () => (
  <Rows
    rows={[ALLOW_OR_DENY, QUESTION]}
    tasks={{ [ALLOW_OR_DENY.id]: "Merge the log", [QUESTION.id]: "x".repeat(200) }}
  />
);

/** A command too long to show whole, and a summary cut short with nothing else to go by. */
export const CutShort = () => (
  <Rows
    rows={[
      needRow("command", {
        actions: ["allow", "deny"],
        summary: "Seed the staging database",
        detail: bash(`psql staging -c "${"INSERT INTO t VALUES (1); ".repeat(12)}`, ["command"]),
      }),
      needRow("summary", {
        actions: ["allow", "deny"],
        summary: "Allow Bash: ".concat("make clean && ".repeat(12)),
        summaryCut: true,
      }),
    ]}
  />
);

/** A question to reply to, and a message the agent never got. */
export const Messages = () => (
  <Rows
    rows={[
      QUESTION,
      needRow("undelivered", {
        kind: "undeliverable",
        label: "Not delivered",
        tone: "danger",
        actions: ["reply", "resend", "dismiss"],
        summary: "Pause after the tests pass",
      }),
    ]}
  />
);

/** A pairing seen on this machine, which can dismiss it, and on a paired device, which can't. */
export const Notices = () => {
  const notice = {
    ...NOTICE,
    kind: "device_paired",
    label: "New device",
    tone: "danger",
    device: DEVICE,
    summary: "A device was paired",
  } as const;
  return (
    <Rows
      rows={[
        needRow("here", { ...notice, actions: ["dismiss"] }),
        needRow("there", { ...notice, device: { ...DEVICE, name: "iPad", address: null } }),
      ]}
    />
  );
};

/** Allow pressed, its answer still on its way. */
export const Pending = () => (
  <Pressed names={["Allow"]}>
    <Rows rows={[ALLOW_OR_DENY]} answer={() => new Promise(() => undefined)} />
  </Pressed>
);

const refusal = (message: string) => () =>
  Promise.reject(Object.assign(new Error(message), { problem: { message } }));

/**
 * Allow pressed and refused, said as the screen says it, in a toast. The toast mounts inside the
 * story's box, so it draws nothing until it shows, and the story is shot once it shows: it draws
 * a render after the refusal, which can come after `Pressed` is done.
 */
function RefusedRow({ answer }: { answer: (path: string) => unknown }) {
  return (
    <ShownOnce selector='.toasts [role="alert"]'>
      <Overlaid>
        <Pressed names={["Allow"]}>
          <Rows rows={[ALLOW_OR_DENY]} answer={answer} />
        </Pressed>
      </Overlaid>
    </ShownOnce>
  );
}

/** Allow refused, with the daemon's words after the toast's own. */
export const Refused = () => <RefusedRow answer={refusal("The approval was already answered.")} />;

/** Allow refused with no words the daemon gave: the toast's own alone. */
export const RefusedWithoutWords = () => <RefusedRow answer={() => ({ unexpected: true })} />;

/** Reply pressed: the reply's field, empty. */
export const Replying = () => (
  <Pressed names={["Reply"]}>
    <Rows rows={[QUESTION]} />
  </Pressed>
);

/** Closed rows, each with how it closed, and an undo on the one dismissed. */
export const Closed = () => (
  <FakeApp answer={answered}>
    <ul className="needs-list">
      {[
        needRow("answered", {
          tone: "neutral",
          summary: "Install the new lint rules",
          closeText: "answered here",
        }),
        needRow("in-terminal", {
          ...agentOf("docs", "docs"),
          tone: "neutral",
          summary: "Edit README.md",
          closeText: "answered in the terminal",
        }),
        needRow("dismissed", {
          ...agentOf("lead"),
          kind: "escalation",
          label: "Escalation",
          tone: "neutral",
          summary: "Should the migration wait for the release?",
          closeText: "dismissed",
          reopenable: true,
        }),
        needRow("gone", {
          agentLabel: "agent 3f9a2c",
          agentShortLabel: "agent 3f9a2c",
          project: null,
          tone: "neutral",
          summary: "Delete the build cache",
          closeText: "agent closed",
        }),
        needRow("resent", {
          kind: "undeliverable",
          label: "Not delivered",
          tone: "neutral",
          summary: "Pause after the tests pass",
          closeText: "sent again",
        }),
        needRow("revoked", {
          ...NOTICE,
          label: "New device",
          tone: "neutral",
          device: DEVICE,
          closeText: "device revoked",
        }),
      ].map((row) => (
        <ClosedRowView key={row.id} row={row} />
      ))}
    </ul>
  </FakeApp>
);
