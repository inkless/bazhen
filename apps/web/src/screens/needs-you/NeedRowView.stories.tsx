import type { NeedRow } from "@bazhen/protocol/web";
import { Overlaid, Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect } from "react";
import { useDraft } from "../../subjects/needs-you.ts";
import type { AskedPageRow } from "../../subjects/asked-pages.ts";
import { usePageAnswers } from "../../subjects/page-answers.ts";
import type { HeldTask } from "../../subjects/fleet.ts";
import { NotebookContext } from "../../shell/addresses.ts";
import { FakeApp } from "../app.fixture.tsx";
import { ClosedRowView, NeedRowView } from "./NeedRowView.tsx";
import { NOTICE, NO_MORE, agentOf, answered, inputOf, needRow } from "./needs.fixture.ts";
import "./needs-you.css";

export default { title: "Need row", component: NeedRowView } satisfies StoryMeta;

const NOW = Date.parse("2026-12-20T10:05:00Z");

type Detail = NonNullable<NeedRow["detail"]>;

/** No story moves a row. */
const still = () => false;

const bash = (command: string, cut: NonNullable<NeedRow["detail"]>["cut"] = []): Detail => ({
  command,
  cut,
  cwd: "/home/dev/api",
  files: null,
  path: null,
  tool: "Bash",
  ...NO_MORE,
});

const ALLOW_OR_DENY = needRow("allow-or-deny", {
  actions: ["allow", "deny"],
  summary: "pnpm db:migrate --env staging",
  detail: { ...bash("pnpm db:migrate --env staging"), titled: true },
  refusesAt: "2026-12-20T10:30:00Z",
});

const QUESTION = needRow("question", {
  kind: "question",
  label: "Question",
  ...agentOf("reviewer", "bazhen"),
  actions: ["reply"],
  summary: "Which branch should I rebase onto, main or release/2.4?",
});

/** What an agent's question to the person has, but for whose it is and what it asks. */
const ASKED = {
  kind: "escalation",
  label: "Question",
  actions: ["reply", "dismiss"],
} satisfies Partial<NeedRow>;

/** Its children, once `words` are in the box of `row`, and a denial left its agent `untold`. */
function Written({
  row,
  words,
  untold = false,
  children,
}: {
  row: NeedRow;
  words: string;
  untold?: boolean;
  children: ReactNode;
}) {
  const { draft, drafts } = useDraft(row.id);
  useEffect(() => {
    drafts.write(row, words);
    if (untold) drafts.denied(row, words, false);
  }, [drafts, row, words, untold]);
  return draft === undefined ? null : children;
}

/** Where the notebook is for the stories, as the daemon says it. */
const NOTEBOOK = "/home/dev/notebook";

/** Rows as the screen lists them, each answering its actions as `answer` says, its task by its id. */
function Rows({
  rows,
  tasks = {},
  pages = {},
  answer = answered,
}: {
  rows: NeedRow[];
  pages?: Readonly<Record<string, AskedPageRow>>;
  tasks?: Readonly<Record<string, HeldTask>>;
  answer?: (path: string) => unknown;
}) {
  return (
    <FakeApp answer={answer}>
      <ul className="needs-list">
        {rows.map((row) => (
          <NeedRowView
            key={row.id}
            row={row}
            ended={false}
            task={tasks[row.id]}
            page={pages[row.id]}
            now={NOW}
            early={still}
          />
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
        summary: "Edit apps/web/src/main.tsx",
        detail: {
          command: null,
          cut: [],
          cwd: null,
          files: null,
          path: "apps/web/src/main.tsx",
          tool: "Edit",
          ...NO_MORE,
        },
      }),
      needRow("summary", {
        actions: ["allow", "deny"],
        summary: "Fetch https://registry.npmjs.org/react",
      }),
      needRow("terminal", {
        ...agentOf("docs", "docs"),
        summary: "Edit README.md",
        answersInTerminal: true,
        agentPlace: "here",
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

const changing = (names: string[], total: number | null): NeedRow["detail"] => ({
  command: null,
  cut: names.length === total ? [] : ["files"],
  cwd: null,
  files: { names, total },
  path: null,
  tool: "fileChange",
  ...NO_MORE,
});

const DEEP = "/home/dev/api/packages/billing/src/invoices";

const asked = (summary: string, tool: string, over: Partial<Detail> = {}) =>
  needRow(summary, {
    actions: ["allow", "deny"],
    summary,
    detail: {
      ...NO_MORE,
      command: null,
      cut: [],
      cwd: null,
      files: null,
      path: null,
      tool,
      ...over,
    },
  });

/**
 * What each harness asks, by a title that says it: a line the title has all of, a script out of
 * the sandbox, an edit, a page, an MCP server's tool, and a file too long to show.
 */
export const Titles = () => (
  <Rows
    rows={[
      asked("npm publish --tag latest", "Bash", {
        ...bash("npm publish --tag latest"),
        says: "Publish version 0.9.2",
        titled: true,
      }),
      asked("rm -rf build dist \u2026", "Bash", {
        ...bash("# Clean up\nrm -rf build dist\npnpm install\npnpm build"),
        input: [
          inputOf("dangerouslyDisableSandbox", "true", { loosens: true }),
          inputOf("timeout", "600000"),
        ],
        says: "Build it again from nothing",
      }),
      asked("Edit src/upload.ts", "Edit", {
        cwd: "/home/dev/api",
        path: "/home/dev/api/src/upload.ts",
        input: [
          inputOf("old_string", "const TRIES = 1;"),
          inputOf("new_string", "const TRIES = 5;\nconst WAIT_MS = 200;"),
        ],
      }),
      asked("Fetch example.com", "WebFetch", {
        input: [
          inputOf("url", "https://example.com/docs/uploads?part=2"),
          inputOf("prompt", "How does an upload go on after the connection drops?"),
        ],
      }),
      asked("linear: create issue", "mcp__linear__create_issue", {
        input: [inputOf("title", "Uploads stop at 2 GB"), inputOf("labels", '["bug"]')],
      }),
      asked("Write docs/uploads.md", "Write", {
        cwd: "/home/dev/api",
        path: "/home/dev/api/docs/uploads.md",
        input: [inputOf("content", "An upload is sent in parts. ".repeat(12), { cut: true })],
        cut: ["input"],
      }),
    ]}
  />
);

/** Files to change: two, more than fit, and none known. */
export const FileChanges = () => (
  <Rows
    rows={[
      needRow("two", {
        actions: ["allow", "deny"],
        summary: "Change 2 files",
        detail: changing([`${DEEP}/totals.ts`, `${DEEP}/totals.test.ts`], 2),
      }),
      needRow("many", {
        actions: ["allow", "deny"],
        summary: "Change 310 files",
        detail: changing(
          Array.from({ length: 24 }, (_, n) => `${DEEP}/fields/field-${n + 1}.ts`),
          310,
        ),
      }),
      needRow("unknown", {
        actions: ["allow", "deny"],
        summary: "Change files",
        detail: changing([], null),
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

/** An agent's task under what it asks, and one with a title at its bound, with nowhere to break. */
export const Tasks = () => (
  <Rows
    rows={[ALLOW_OR_DENY, QUESTION]}
    tasks={{
      [ALLOW_OR_DENY.id]: { taskId: "task_214", shortId: "LK-214", title: "Merge the log" },
      [QUESTION.id]: { taskId: "task_198", shortId: "LK-198", title: "x".repeat(200) },
    }}
  />
);

/**
 * What agents ask: a title with text and a list below it, links among them; and one from before
 * titles were, all in one line.
 */
export const TitleAndText = () => (
  <NotebookContext value={NOTEBOOK}>
    <Rows
      rows={[
        needRow("asked", {
          ...ASKED,
          ...agentOf("LK-214", "lark"),
          summary: `May I take the old search page away on Monday?\n\nNobody opened it last month, and it is an hour's work to bring back.\n\n- What it could do, and where that is now: ${NOTEBOOK}/projects/lark/tasks/LK-214/search.html\n- Until Monday I go on with the new page.\n\nI recommend yes.`,
        }),
        needRow("asked-before", {
          ...ASKED,
          ...agentOf("LK-198", "lark"),
          summary:
            "The invoice totals are off by a cent in 3 of 200 files: do I round each line, or only the sum? Each line is what the old program did, the sum is what the law asks for. I would take the sum. And may I mend the old files too?",
        }),
      ]}
    />
  </NotebookContext>
);

/** Questions with answers to pick from, beside a permission request. */
export const AnswersToPick = () => (
  <NotebookContext value={NOTEBOOK}>
    <Rows
      rows={[
        needRow("allowed", {
          actions: ["allow", "deny"],
          ...agentOf("LK-207", "lark"),
          summary: "Run the tests",
          detail: bash("make test"),
        }),
        needRow("picks", {
          ...ASKED,
          ...agentOf("LK-214", "lark"),
          summary: `May I take the old search page away on Monday?\n\nNobody opened it last month, and it is an hour's work to bring back.\n\n- What it could do, and where that is now: ${NOTEBOOK}/projects/lark/tasks/LK-214/search.html\n- Until Monday I go on with the new page.`,
          asks: [
            {
              question: null,
              options: [
                { label: "Yes", why: "I take it away on Monday", recommended: true },
                { label: "Not yet", why: "I ask again in a month", recommended: false },
                {
                  label: "Keep it",
                  why: "I put a link to it on the new page",
                  recommended: false,
                },
              ],
              many: false,
            },
          ],
        }),
        needRow("picks-short", {
          ...ASKED,
          ...agentOf("LK-198", "lark"),
          summary: "Tabs or spaces in the new files?",
          asks: [
            {
              question: null,
              options: ["Tabs", "Spaces"].map((label) => ({
                label,
                why: null,
                recommended: false,
              })),
              many: false,
            },
          ],
        }),
      ]}
    />
  </NotebookContext>
);

const offer = (label: string, why: string | null = null, recommended = false) => ({
  label,
  why,
  recommended,
});

/** What a harness asks: several questions at once, and one that only its terminal answers. */
export const AskedByAHarness = () => (
  <Rows
    rows={[
      needRow("several", {
        ...ASKED,
        ...agentOf("LK-214", "lark"),
        kind: "question",
        label: "Question",
        summary: "Which date format should the export use? / What goes in it?",
        asks: [
          {
            question: "Which date format should the export use?",
            options: [
              offer("Year first", "2026-03-09, sorts by itself", true),
              offer("As on this computer", "Each reader sees the form they know"),
            ],
            many: false,
          },
          {
            question: "What goes in it?",
            options: [
              offer("Open tasks"),
              offer("Finished tasks", "Of the last 30 days"),
              offer("Notes", "Without their pictures"),
            ],
            many: true,
          },
        ],
      }),
      needRow("terminal", {
        ...ASKED,
        ...agentOf("LK-198", "lark"),
        actions: [],
        answersInTerminal: true,
        kind: "question",
        label: "Question",
        summary: "Which of these two layouts do you like better?",
        asks: [
          {
            question: null,
            options: [
              offer("Side by side", "The list stays in view"),
              offer("One below the other", "More room for long lines"),
            ],
            many: false,
          },
        ],
      }),
    ]}
  />
);

const DECISIONS = [
  "When is the cart cleared after a card was refused?",
  "Does the bank's reason show?",
  "Who hears of a refused card?",
  "May a cart wait for the next day?",
  "How long is a copy kept?",
  "Does the order keep its number?",
  "Is it told by mail too?",
];

/** The page the question `id` is about, with `count` decisions, those numbered `done` answered. */
const askedPage = (id: string, count: number, done: readonly number[] = []): AskedPageRow => ({
  id,
  address: `tasks/LK-214/${id}.html`,
  decisionCount: count,
  answeredCount: done.length,
  decisions: DECISIONS.slice(0, count)
    .map((question, at) => ({ number: at + 1, question, isAnswered: done.includes(at + 1) }))
    .filter(({ isAnswered }) => count <= 4 || !isAnswered)
    .slice(0, 4),
});

const aboutPage = (id: string) =>
  needRow(id, {
    ...ASKED,
    ...agentOf("LK-214", "larkspur"),
    summary:
      "How should a refused card work?\n\nThe design is ready. I recommend an answer to each.",
  });

/** Its child, once a decision of the page at `place` is picked in this browser and not sent. */
function Picked({ place, children }: { place: string; children: ReactNode }) {
  const { given, give } = usePageAnswers(place);
  useEffect(() => give(DECISIONS[0] ?? "", { pick: "Once it is paid", shown: "1" }), [give]);
  return given.size === 0 ? null : children;
}

/** Questions about a page: nothing answered, some of it, and more decisions than are shown. */
export const AboutAPage = () => (
  <Rows
    rows={["new", "some", "many"].map(aboutPage)}
    pages={{
      new: askedPage("new", 4),
      some: askedPage("some", 4, [1, 2]),
      many: askedPage("many", 7, [1]),
    }}
  />
);

/** One with an answer picked in this browser that isn't sent. */
export const AboutAPagePicked = () => (
  <FakeApp answer={answered}>
    <Picked place="tasks/LK-214/picked.html">
      <ul className="needs-list">
        <NeedRowView
          row={aboutPage("picked")}
          ended={false}
          task={undefined}
          page={askedPage("picked", 4)}
          now={NOW}
          early={still}
        />
      </ul>
    </Picked>
  </FakeApp>
);

/** One the person answers in their own words. */
export const AboutAPageReplying = () => (
  <Pressed names={["Reply"]}>
    <Rows rows={[aboutPage("reply")]} pages={{ reply: askedPage("reply", 2) }} />
  </Pressed>
);

/** A command too long to show whole, and a summary cut short with nothing else to go by. */
export const CutShort = () => (
  <Rows
    rows={[
      needRow("command", {
        actions: ["allow", "deny"],
        summary: `psql staging -c "${"INSERT INTO t VALUES (1); ".repeat(4)}\u2026`,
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

/** A notice, which names no agent. */
export const Notices = () => (
  <Rows
    rows={[
      needRow("changed", {
        ...NOTICE,
        kind: "program_confirmed",
        label: "Program confirmed",
        tone: "caution",
        actions: ["dismiss"],
        summary: "The program notify was confirmed on a paired device: Pixel",
      }),
    ]}
  />
);

/** What came of a plugin, each with the way to it. */
export const PluginNotices = () => (
  <Rows
    rows={[
      needRow("confirmed", {
        ...NOTICE,
        kind: "plugin_confirmed",
        label: "Plugin confirmed",
        tone: "caution",
        actions: ["dismiss"],
        summary: "The plugin tickets was confirmed on a paired device: Pixel",
      }),
      needRow("failed", {
        ...NOTICE,
        kind: "plugin_failed",
        label: "Plugin failed",
        tone: "danger",
        actions: ["dismiss"],
        summary:
          "The plugin tickets no longer runs: its plugin.toml is for api 0.1 and this Bazhen takes 0.2: see bazhen docs plugins",
      }),
    ]}
  />
);

/** Allow pressed, its answer still on its way. */
export const Pending = () => (
  <Pressed names={["Allow"]}>
    <Rows rows={[ALLOW_OR_DENY]} answer={() => new Promise(() => undefined)} />
  </Pressed>
);

/** Deny with a reason pressed: the box for it, and only what sends or leaves it. */
export const DenyingWithAReason = () => (
  <Pressed names={["Deny with a reason"]}>
    <Rows rows={[ALLOW_OR_DENY]} />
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

/** Reply pressed on a message the agent never got: its box, and the row's other actions after. */
export const Replying = () => (
  <Pressed names={["Reply with new text"]}>
    <Rows
      rows={[
        needRow("undelivered", {
          kind: "undeliverable",
          label: "Not delivered",
          tone: "danger",
          actions: ["reply", "resend", "dismiss"],
          summary: "Pause after the tests pass",
        }),
      ]}
    />
  </Pressed>
);

/** Questions an agent asked, each with its own box from the start, one with a long name. */
export const Questions = () => (
  <Rows
    rows={[
      needRow("escalation", {
        ...ASKED,
        ...agentOf("lark-3", "lark"),
        summary:
          "Two windows changed the same line. Keep the newer one, or keep both and mark them?",
      }),
      needRow("long-name", {
        ...ASKED,
        ...agentOf("n".repeat(64), "lark"),
        summary: "May I delete the old build folder?",
      }),
    ]}
  />
);

/** What an agent on another computer asks, which only its own screen can answer. */
export const Remote = () => (
  <Rows
    rows={[
      needRow("there", {
        kind: "question",
        label: "Question",
        ...agentOf("lark-3", "lark"),
        summary: "It asks for permission",
        actions: [],
        answersInTerminal: true,
        agentPlace: "elsewhere",
      }),
    ]}
  />
);

/** Where a story's page is, as an agent prints it. */
const at = (path: string) => `${window.location.origin}${path}`;

/**
 * Questions with addresses: a page of the app's, sites, one of them long, and what is no link: a
 * file's name, an address the question is cut within, and one in what a person allows.
 */
export const Addresses = () => (
  <FakeApp answer={answered}>
    <ul className="needs-list">
      {[
        needRow("page", {
          ...ASKED,
          ...agentOf("lark-3", "lark"),
          summary: `Design to read: ${at("/notebook/projects/lark/tasks/LK-214/design.html")}. Choices: A, the list alone, or B, the list beside the page?`,
        }),
        needRow("sites", {
          ...ASKED,
          ...agentOf("lark-4", "lark"),
          summary: `Merge https://git.example/lark/web/pull/1675 (part of ${at("/tasks/LK-198")})? Its log: https://ci.example/runs/${"0123456789".repeat(12)}/log.txt`,
        }),
        needRow("cut", {
          ...ASKED,
          ...agentOf("lark-5", "lark"),
          summary: `Keep design.html as it is? The pictures are at ${at("/notebook/projects/lark/ta")}`,
          summaryCut: true,
        }),
        needRow("allowed", {
          actions: ["allow", "deny"],
          summary: "Fetch https://registry.npmjs.org/react",
          detail: bash("curl https://registry.npmjs.org/react"),
        }),
      ].map((row) => (
        <NeedRowView
          key={row.id}
          row={row}
          ended={false}
          task={undefined}
          now={NOW}
          early={still}
        />
      ))}
      {[
        needRow("answered", {
          ...ASKED,
          ...agentOf("lark-3", "lark"),
          tone: "neutral",
          summary: `Is ${at("/notebook/projects/lark/tasks/LK-190/plan.md")} right, or shall I split it as https://git.example/lark/web/issues/12 says?`,
          closeText: "answered here",
          closedAt: "2026-12-20T10:01:00Z",
        }),
      ].map((row) => (
        <ClosedRowView key={row.id} row={row} now={NOW} />
      ))}
    </ul>
  </FakeApp>
);

const ENDED = needRow("ended", {
  ...ASKED,
  ...agentOf("lark-3", "lark"),
  summary: "Keep the newer one, or keep both and mark them?",
});

/** A question answered elsewhere while the person was still writing. */
export const EndedUnderWords = () => (
  <FakeApp answer={answered}>
    <Written row={ENDED} words="Keep both, and mark the one from the other window.">
      <ul className="needs-list">
        <NeedRowView row={ENDED} ended task={undefined} now={NOW} early={still} />
      </ul>
    </Written>
  </FakeApp>
);

/** A denial whose reason the agent may not have got: the words stay, to be copied. */
export const DeniedWithoutTheReason = () => (
  <FakeApp answer={answered}>
    <Written row={ALLOW_OR_DENY} words="Not today. Run it against your own copy first." untold>
      <ul className="needs-list">
        <NeedRowView row={ALLOW_OR_DENY} ended task={undefined} now={NOW} early={still} />
      </ul>
    </Written>
  </FakeApp>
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
          closedAt: "2026-12-20T10:04:50Z",
        }),
        needRow("in-terminal", {
          ...agentOf("docs", "docs"),
          tone: "neutral",
          summary: "Edit README.md",
          closeText: "answered in the terminal",
          closedAt: "2026-12-20T09:41:00Z",
        }),
        needRow("unanswered", {
          tone: "neutral",
          summary: "Run the migration against staging",
          closeText: "nobody answered: refused",
          closedAt: "2026-12-20T03:10:00Z",
          unanswered: true,
        }),
        needRow("dismissed", {
          ...agentOf("lead"),
          kind: "escalation",
          label: "Question",
          tone: "neutral",
          summary: "Should the migration wait for the release?",
          closeText: "dismissed",
          closedAt: "2026-12-19T16:20:00Z",
          reopenable: true,
        }),
        needRow("gone", {
          agentLabel: "agent 3f9a2c",
          agentShortLabel: "agent 3f9a2c",
          project: null,
          tone: "neutral",
          summary: "Delete the build cache",
          closeText: "agent closed",
          closedAt: "2026-12-19T09:00:00Z",
        }),
        needRow("resent", {
          kind: "undeliverable",
          label: "Not delivered",
          tone: "neutral",
          summary: "Pause after the tests pass",
          closeText: "sent again",
          closedAt: "2026-12-18T14:30:00Z",
        }),
      ].map((row) => (
        <ClosedRowView key={row.id} row={row} now={NOW} />
      ))}
    </ul>
  </FakeApp>
);

const REASON =
  "The build only takes the sources as they are and writes what it makes into its own folder, which is emptied before each run. It changes no file that is kept, asks for no password and publishes nothing, so the worst that can come of it is a few minutes lost and a folder that can be thrown away again.";

/**
 * Closed rows whose parts are longer than their line: the approver's whole reason, one with nowhere
 * to break, and an agent's name as long as one may be, each beside a request too long for its line;
 * then one with little to say.
 */
export const ClosedAtLength = () => (
  <FakeApp answer={answered}>
    <ul className="needs-list">
      {[
        needRow("allowed", {
          ...agentOf("lark-6", "lark"),
          tone: "neutral",
          summary: "pnpm build --filter web --out-dir build/web --report build/sizes.json --clean",
          closeText: `the approver said yes: ${REASON}`,
          closedAt: "2026-12-20T04:05:00Z",
        }),
        needRow("refused", {
          ...agentOf("n".repeat(64), "lark"),
          tone: "neutral",
          summary:
            "curl -X DELETE https://registry.example/lark/web/packages/release-2.4 --retry 3",
          closeText: `the approver said no: ${"0123456789".repeat(30)}`,
          closedAt: "2026-12-20T03:05:00Z",
        }),
        needRow("undone", {
          ...agentOf("n".repeat(64), "lark"),
          kind: "escalation",
          label: "Question",
          tone: "neutral",
          summary: "Should the migration wait for the release, or go out with the fix on Monday?",
          closeText: "dismissed on a paired device",
          closedAt: "2026-12-20T02:05:00Z",
          reopenable: true,
        }),
        needRow("short", {
          tone: "neutral",
          summary: "Edit README.md",
          closeText: "answered here",
          closedAt: "2026-12-20T01:05:00Z",
        }),
      ].map((row) => (
        <ClosedRowView key={row.id} row={row} now={NOW} />
      ))}
    </ul>
  </FakeApp>
);
