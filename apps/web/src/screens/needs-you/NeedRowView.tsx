import {
  AnswerAttentionRequest,
  type AskedQuestion,
  type ApprovalDecision,
  type ApprovalFiles,
  type ApprovalInput,
  SendMessageRequest,
} from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import {
  type FocusEvent,
  Fragment,
  type KeyboardEvent,
  type ReactNode,
  memo,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { useHost } from "../../host/hooks.ts";
import { Addressed } from "../../shell/Addressed.tsx";
import { useProjectName } from "../../shell/project.tsx";
import { RouteLink, navigate } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { failedFor, useToast } from "../../shell/toasts.tsx";
import {
  type Answered,
  CLOSED_STEP,
  type NeedActions,
  type NeedRow,
  type Outcome,
  UNANSWERED,
  useDraft,
  useNeedActions,
  useNeedsYou,
} from "../../subjects/needs-you.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import type { AskedPageRow } from "../../subjects/asked-pages.ts";
import type { HeldTask } from "../../subjects/fleet.ts";
import { usePageLayout } from "../../subjects/page-layout.ts";
import { placeOf } from "../../subjects/task-files.ts";
import { RemoteTag } from "../../subjects/RemoteTag.tsx";
import { AgentLabel, saidAgent } from "../../subjects/agent-name.tsx";
import { taskName } from "../../subjects/tasks.ts";
import { typesText } from "../../shell/keys/match.ts";
import { alone } from "../row-keys.ts";
import { SENDS, isSendKey, sendOn } from "../send-key.ts";
import { AskedText } from "./AskedText.tsx";
import { PageCard } from "./PageCard.tsx";
import { Question } from "./Question.tsx";
import {
  firstLineOf,
  isAnswer,
  leftOpen,
  nextOpen,
  partsOf,
  pickedAfter,
  questionFor,
  replyOf,
} from "./asked-text.ts";
import { ago, becomesNo, waited } from "./waited.ts";
import "../tasks/task-page.css";

/** A reply goes as a message, so it is held to a message's length. */
const REPLY_MAX = SendMessageRequest.shape.body.maxLength ?? undefined;

const REASON_MAX = AnswerAttentionRequest.shape.reason.unwrap().maxLength ?? undefined;

/**
 * How long the words for the question `at` may be, given the other `answers`: all that may be picked
 * and written goes in the same message.
 */
function wordsMax(
  asks: readonly AskedQuestion[],
  answers: readonly Answered[],
  at: number,
): number | undefined {
  if (asks.length === 0 || REPLY_MAX === undefined) return REPLY_MAX;
  const most = answers.map(({ text }, one) => ({
    picks: asks[one]?.options.map(({ label }) => label) ?? [],
    text: one === at || text.trim() === "" ? "x" : text,
  }));
  return Math.max(REPLY_MAX - replyOf(asks, most).length, 0);
}

type Action = NeedRow["actions"][number];

/** The order a row's actions are drawn in; the first it offers is its primary one. */
const DRAWN: readonly Action[] = ["allow", "deny", "reply", "resend", "dismiss"];

/** What each button that acts at once is called. */
const NAMES = {
  allow: "Allow",
  deny: "Deny",
  resend: "Send the message again",
  dismiss: "Dismiss",
} as const;

/** The kinds of notice that say something of a plugin. */
const OF_PLUGINS: ReadonlySet<string> = new Set([
  "plugin_confirmed",
  "plugin_stopped",
  "plugin_failed",
]);

/** The kinds whose main answer is words, so their reply's box shows from the start. */
const ASKS: ReadonlySet<string> = new Set(["question", "escalation"]);

/** The action each key takes on the row focus is on or in: the first of its own the row offers. */
const KEYS: Readonly<Record<string, readonly Action[]>> = {
  a: ["allow"],
  d: ["deny", "dismiss"],
  r: ["reply"],
};

/** The keys that pick an answer of those a question offers, in their order. */
const PICKS: readonly string[] = ["1", "2", "3", "4"];

const ROW_KEYS: ReadonlySet<string> = new Set([...Object.keys(KEYS), ...PICKS]);

/** Whether a key acts on the row focus is on or in. */
export const actsOnRow = (event: KeyboardEvent) => ROW_KEYS.has(event.key) || isSendKey(event);

/** An item that says nothing of what it asks: one array, so that nothing is drawn again for it. */
const NO_ASKS: readonly AskedQuestion[] = [];

/** Whether `element` is a box for the person's words: a card has no other text fields. */
const isBox = (element: EventTarget | null) => element instanceof HTMLTextAreaElement;

/** The presses that land where a pointer is; a key's or a screen reader's goes where focus is. */
const POINTED: ReadonlySet<string> = new Set(["mouse", "touch", "pen"]);

/** What a refusal says when it carries no words of the daemon's. */
const FAILED = "That didn't go through.";

/** The daemon's words for why an action failed, read from the error the action rejected with. */
export function failureOf(error: unknown): string {
  if (typeof error !== "object" || error === null || !("problem" in error)) return FAILED;
  const { problem } = error;
  if (typeof problem !== "object" || problem === null || !("message" in problem)) return FAILED;
  return typeof problem.message === "string" ? problem.message : FAILED;
}

/**
 * Whether the daemon itself said no. Any other failure may have come after it did what was asked:
 * an answer lost on its way back looks the same as a request that never arrived.
 */
const saidNo = (error: unknown) => typeof refusalOf(error).code === "string";

/** What names a row: what an agent asks by its title, where it has one, and any other whole. */
const titleOf = ({ kind, summary }: NeedRow) => (ASKS.has(kind) ? firstLineOf(summary) : summary);

/** Whom a row is about, for words away from it: its agent, else what it says, quoted. */
const whose = (row: NeedRow): ReactNode =>
  row.agentLabel === null ? quoted(row) : <AgentLabel label={row.agentLabel} />;

const quoted = (row: NeedRow) => `\u201c${titleOf(row)}\u201d`;

/**
 * One try of an action on a row, kept under its key so trying again can't do it twice. It is
 * pending while its request is in flight, whatever the row does meanwhile, and once it lands,
 * until the row it was made on changes, as the view says the daemon did it. A refusal stays
 * until it's tried again.
 */
interface Attempt {
  readonly label: string;
  /** For words sent: what to say of a failure that isn't the daemon's no, as they may be there. */
  readonly doubt: ReactNode;
  readonly key: string;
  readonly run: (key: string) => Promise<void>;
  readonly row: NeedRow;
  readonly flying: boolean;
  readonly failure: string | null;
  /** The failure was the daemon's no. */
  readonly refused: boolean;
}

function useAttempt(row: NeedRow, actions: NeedActions) {
  const [attempt, setAttempt] = useState<Attempt | null>(null);
  const current =
    attempt !== null && (attempt.flying || attempt.failure !== null || attempt.row === row)
      ? attempt
      : null;
  const pending = current !== null && current.failure === null;
  const start = useCallback((next: Attempt) => {
    setAttempt(next);
    const settle = (failure: string | null, refused = false) =>
      setAttempt((was) => (was === next ? { ...next, flying: false, failure, refused } : was));
    next.run(next.key).then(
      () => settle(null),
      (error: unknown) => settle(failureOf(error), saidNo(error)),
    );
  }, []);
  const act = (label: string, run: (key: string) => Promise<void>, doubt?: ReactNode) => {
    if (pending) return;
    const key = actions.newKey();
    start({ label, doubt, key, run, row, flying: true, failure: null, refused: false });
  };
  useRefusalToast(current, row, start);
  return { act, pending, flying: current?.flying === true, label: current?.label };
}

/**
 * Says a refused attempt in a toast that stays, naming whom its row is about, with a try again
 * under the same key, made on the row as it is then. It closes once the attempt is tried again or
 * replaced, or the row goes.
 */
function useRefusalToast(current: Attempt | null, row: NeedRow, start: (next: Attempt) => void) {
  const { show, close } = useToast();
  const latest = useRef(row);
  useEffect(() => {
    latest.current = row;
  }, [row]);
  const refused = current !== null && current.failure !== null ? current : null;
  useEffect(() => {
    if (refused === null) return undefined;
    const words = refused.failure;
    const said = refused.refused ? undefined : refused.doubt;
    const detail = [
      words === null || words === FAILED ? [] : words,
      refused.doubt === undefined
        ? []
        : "Try again sends the words you sent, not any written since.",
    ].flat();
    const key = show(said ?? failedFor(refused.label, whose(refused.row)), {
      failure: true,
      detail: detail.length === 0 ? undefined : detail.join(" "),
      action: {
        label: "Try again",
        onAction: () => start({ ...refused, row: latest.current, flying: true, failure: null }),
      },
    });
    return () => close(key);
  }, [refused, show, close, start]);
}

/** `name` with each character that isn't drawn, or turns the text around it, spelled out. */
function spelled(name: string): string {
  return name.replace(
    /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu,
    (char) => `\\u{${(char.codePointAt(0) ?? 0).toString(16)}}`,
  );
}

/** `text` as `spelled` has it, but in its lines and with its tabs. */
const spelledLines = (text: string) =>
  text
    .split("\n")
    .map((line) => line.split("\t").map(spelled).join("\t"))
    .join("\n");

/** The files a request would change, one a line, then how many it would besides. */
function Files({ files }: { files: ApprovalFiles }) {
  const more = (files.total ?? files.names.length) - files.names.length;
  const named = files.names.length > 0;
  return (
    <>
      {named && (
        <ul className="need-files">
          {files.names.map((name, at) => (
            <li key={at}>
              <code>{spelled(name)}</code>
            </li>
          ))}
        </ul>
      )}
      {more > 0 && <p className="need-more">{moreFiles(more, named)}</p>}
    </>
  );
}

function moreFiles(count: number, named: boolean): string {
  const files = count === 1 ? "file" : "files";
  return named ? `and ${count} more ${files}` : `${count} ${files}`;
}

/**
 * What an open row is about. Only what an agent asks in its own words is drawn as text, with its
 * addresses links: what a person allows is read as it is, and not followed.
 */
const Said = ({ row }: { row: NeedRow }) =>
  ASKS.has(row.kind) ? (
    <AskedText text={row.summary} isCut={row.summaryCut} />
  ) : (
    <h2 className="need-summary" data-line={isLine(row) || undefined}>
      {told(row)}
    </h2>
  );

/** What a closed row was about, on its one line. */
function SaidOnce({ row }: { row: NeedRow }) {
  if (!ASKS.has(row.kind)) return told(row);
  const title = titleOf(row);
  return <Addressed text={title} isCut={row.summaryCut && title === row.summary} />;
}

/** A summary that isn't a question's, which shows that it is cut. */
const told = ({ summary, summaryCut }: NeedRow) =>
  summaryCut && !summary.endsWith("\u2026") ? `${summary}\u2026` : summary;

/** What a tool is called with, each by its name there. */
function Inputs({ inputs }: { inputs: readonly ApprovalInput[] }) {
  if (inputs.length === 0) return null;
  return (
    <dl className="need-inputs">
      {inputs.map(({ name, text, cut, loosens }) => (
        <div key={name} data-loosens={loosens || undefined}>
          <dt>{spelled(name)}</dt>
          <dd>
            <code>{spelledLines(text)}</code>
            {cut && <span className="need-more"> … cut short here</span>}
          </dd>
        </div>
      ))}
    </dl>
  );
}

/**
 * What an approval asks to do beside what its title says all of: what takes a guard away, then its
 * tool with its command, else the files it acts on, then what else the tool is called with.
 */
function Detail({ row: { detail, summary, summaryCut } }: { row: NeedRow }) {
  if (detail === null) return null;
  const { tool, command, path, files, input } = detail;
  const titled = detail.titled && !summaryCut;
  const main = titled ? null : (command ?? (files === null ? path : null));
  // Beside a command nothing else names the path, but for a title that ends with it.
  const beside = command !== null && files === null && path !== null && !summary.endsWith(path);
  const isTold = detail.titled || summary.includes(tool);
  if (main === null && files === null && !beside && input.length === 0 && isTold) return null;
  return (
    <div className="need-detail">
      <Inputs inputs={input.filter((given) => given.loosens)} />
      {!titled && (
        <div>
          <span className="need-tool">{main === null ? tool : `${tool}  `}</span>
          {main !== null && <code>{spelledLines(main)}</code>}
        </div>
      )}
      {files !== null && <Files files={files} />}
      {beside && <Inputs inputs={[{ name: "path", text: path, cut: false, loosens: false }]} />}
      <Inputs inputs={input.filter((given) => !given.loosens)} />
    </div>
  );
}

/** Why, in the agent's own words, said to be so: a harmless sentence can stand by any command. */
function Claim({ row: { detail } }: { row: NeedRow }) {
  if (detail === null || detail.says === null) return null;
  return <p className="need-note">The agent says: {spelled(detail.says)}</p>;
}

/** Whether a row's title is a shell's line, whose letters have to be told apart. */
const isLine = ({ detail }: NeedRow) =>
  detail !== null && detail.command !== null && detail.path === null;

/** Where all of what a row is about can be read. No screen shows an undelivered message whole. */
function whereWhole({ kind, detail, summaryCut }: NeedRow): string {
  const unnamed = detail?.files?.names.length === 0;
  if (unnamed && (summaryCut || detail.cut.some((field) => field !== "files")))
    return "This request is cut short here, and the files it would change are shown only in the agent's terminal. Read all of it there before you allow it.";
  if (unnamed)
    return "The files it would change are shown only in the agent's terminal. Read them there before you allow it.";
  const short =
    detail?.input.filter((input) => input.cut).map((input) => spelled(input.name)) ?? [];
  if (kind === "approval" && short.length > 0)
    return `This request is cut short here, in ${short.join(", ")}. Read all of it in the agent's terminal before you allow it.`;
  if (kind === "approval")
    return "This request is cut short here. Read all of it in the agent's terminal before you allow it.";
  if (kind === "undeliverable")
    return "This message is cut short here. Whoever sent it has all of it.";
  return "This is cut short here. Read all of it in the agent's terminal.";
}

/** That the row doesn't show all of what it is about, so nobody allows what they haven't seen. */
function CutShort({ row }: { row: NeedRow }) {
  if (!row.summaryCut && (row.detail === null || row.detail.cut.length === 0)) return null;
  return <p className="need-cut">{whereWhole(row)}</p>;
}

/** The one thing worth saying about a row besides its actions, if there is one. */
function Note({ row }: { row: NeedRow }) {
  if (row.answersInTerminal)
    return <p className="need-note">Answer it in the agent&apos;s terminal.</p>;
  if (row.detail?.files != null && row.detail.path !== null)
    return (
      <p className="need-note">{`It also asks to write anywhere in ${spelled(row.detail.path)}. Allowing it here allows only this change.`}</p>
    );
  if (row.detail?.cwd != null)
    return <p className="need-note">{`Working directory ${row.detail.cwd}`}</p>;
  return null;
}

/** What came of a denial's reason, by its outcome. */
const DENIED: Partial<Record<Outcome, string>> = {
  told: "Denied. The agent has your reason.",
  untold: "Denied. The agent may not have got your reason.",
  unknown: "Denied. It isn't known whether the agent got your reason.",
};

/** What a card holds that was never sent: words alone, or an answer picked, with words or without. */
type Unsent = "nothing" | "words" | "answer";

/** `Unsent` in a sentence: what it is called, what stands for it, and what becomes of it. */
const UNSENT = {
  words: { it: "them", were: "your words weren't", can: "your words can't" },
  answer: { it: "it", were: "your answer wasn't", can: "your answer can't" },
} as const;

/**
 * Why the words in a row's box can't be sent from it, or what came of them. `closed` is how the
 * daemon says its item closed, where that is known.
 */
function whyOver(
  ended: boolean,
  outcome: Outcome,
  unsent: Unsent,
  denies: boolean,
  closed: string | null = null,
): string {
  const words = unsent === "nothing" ? null : UNSENT[unsent];
  const copyIt = words !== null ? " Copy it if you still need it." : "";
  const denied = DENIED[outcome];
  if (denied !== undefined) return `${denied}${copyIt}`;
  if (denies && !ended && outcome === "none") {
    return `This request can't be answered here now, so your reason can't be sent.${copyIt}`;
  }
  const copy = words === null ? "" : ` Copy ${words.it} if you still need ${words.it}.`;
  if (outcome === "unsure") {
    const why = ended ? "This has closed" : "This agent takes no messages now";
    return `${why}, and it isn't known whether your answer arrived. Look in the agent's terminal before you send it again.`;
  }
  if (outcome === "sent") {
    return words === null
      ? "Your reply was sent."
      : `Your reply was sent without ${unsent === "words" ? "these words" : "this answer"}.${copy}`;
  }
  if (!ended) {
    return words === null
      ? "This agent takes no messages now."
      : `This agent takes no messages now, so ${words.can} be sent.${copy}`;
  }
  const elsewhere =
    closed === null ? "This was closed or answered elsewhere" : `This has closed (${closed})`;
  const why = outcome === "dismissed" ? "You dismissed this" : elsewhere;
  return words === null ? `${why}.` : `${why}, so ${words.were} sent.${copy}`;
}

/** What `whyOver` says of a row that has ended, which the open rows no longer say anything of. */
function EndedWhy({
  id,
  outcome,
  unsent,
  denies,
}: {
  id: string;
  outcome: Outcome;
  unsent: Unsent;
  denies: boolean;
}) {
  const needs = useNeedsYou(CLOSED_STEP);
  const shown = needs.status === "loading" ? undefined : needs.data;
  const closed = shown?.closed.find((row) => row.id === id);
  return whyOver(true, outcome, unsent, denies, closed?.closeText);
}

/** Copies the words of a box that can't be sent; not drawn where the page has no clipboard. */
function CopyWords({ text }: { text: string }) {
  const host = useHost();
  const { show } = useToast();
  if (!host.capabilities.has("copy")) return null;
  const copy = () =>
    host.copy(text).then(
      () => show("Copied your words."),
      () =>
        show("Your words weren't copied.", {
          failure: true,
          detail: "Select them in their box and copy them from there.",
        }),
    );
  return (
    <Button data-reply="" onPress={() => void copy()}>
      Copy
    </Button>
  );
}

/**
 * One row of what needs the person, with exactly the actions the daemon offers for it. An action
 * pressed stays pending until the view shows its row changed; a refusal shows in a toast, with a
 * try again that can't do it twice, and the row offers its actions again. The row itself takes
 * focus from the list's keys, and Enter on it opens its agent's terminal, as its button does. A, D
 * and R press its buttons while focus is on it or in it, but for its reply's own; a held key's
 * repeats press nothing, as the next row may have focus by then. A click or tap presses nothing
 * while `early` says the row has only just moved.
 *
 * A question's reply has its box from the start, which takes no focus until the person gives it;
 * R goes into it and Escape back to the row. Its words are kept as drafts are. A row that has
 * `ended` under them says so, and offers them to copy or discard: were it to go, focus would pass
 * to the next row, and the letters still being typed would press that one's buttons. An answer no
 * word came back of may have arrived, and the row says that too, so nobody sends it twice.
 *
 * Where a question offers answers, one is picked above that box and sent by Send, with what is
 * written there below it as one text; 1 to 4 pick one and go on to Send. A pick is kept as words
 * are. Several that a harness asks at once have a list and a box each and are sent as one, once
 * each has an answer; 1 to 4 go on to the next that has none. Enter with ⌘ or Ctrl does what Send
 * does, from the row, its answers and its box, and never what another button does. A reason goes by
 * it from its box alone.
 *
 * A question about a page is answered there: it has what the page asks and the way to it, and a box
 * only once the person wants to answer all of it in their own words.
 *
 * A denial's reason has the same box, once asked for: while it shows, the row offers only to deny
 * with it, by its own button, so no key or button answers the request without the words written.
 * The daemon closes the item before it says whether the agent was given them, so the row stays
 * till then, and after it where the agent may not have been.
 */
export const NeedRowView = memo(function NeedRowView({
  row,
  ended,
  task,
  page,
  now,
  early,
}: {
  row: NeedRow;
  /** It is open no more, and is drawn for the words in its box. */
  ended: boolean;
  /** The task its agent holds, where that is known to be one. */
  task: HeldTask | undefined;
  /** What the page asks that it is about, where it is about one. */
  page?: AskedPageRow | undefined;
  now: number;
  early: (id: string) => boolean;
}) {
  const actions = useNeedActions();
  const { act, pending: waiting, flying, label } = useAttempt(row, actions);
  // A row that has ended changes no more, so what was done waits for nothing past its answer.
  const pending = ended ? flying : waiting;
  const { draft, drafts } = useDraft(row.id);
  const { text, picks } = draft ?? UNANSWERED;
  const { asks: questions = NO_ASKS } = row;
  const several = questions.length > 1;
  const answers = [
    { text, picks },
    ...questions.slice(1).map((_, at) => draft?.more[at] ?? UNANSWERED),
  ];
  const answer = replyOf(questions, answers);
  const isWritten = answers.some((one) => one.text !== "");
  const isPicked = answers.some((one) => one.picks.length > 0);
  const unsent: Unsent = isPicked ? "answer" : isWritten ? "words" : "nothing";
  // Focus in the box keeps it, whatever came of the item: with the box gone, focus would pass on
  // and the letters with it.
  const inHand = draft !== undefined && (draft.typing || !draft.putAway);
  const [replying, setReplying] = useState(inHand);
  const card = useRef<HTMLLIElement>(null);
  const sender = useRef<HTMLButtonElement>(null);
  const holdsFocus = useRef(false);
  const pressing = useRef<AbortController>(null);
  const offers = (action: Action) => !ended && row.actions.includes(action);
  const asks = ASKS.has(row.kind) && page === undefined;
  // The box of an approval takes why it is denied: nothing else is said to an agent waiting on one.
  const denies = row.kind === "approval" && !row.actions.includes("reply");
  const takesWords = offers(denies ? "deny" : "reply");
  const boxed = takesWords ? asks || replying : inHand;
  const outcome = draft?.outcome ?? "none";
  const sent = outcome === "sent" || DENIED[outcome] !== undefined;
  const over = boxed && !takesWords && (sent || !pending);
  const reply = denies ? "Your reason" : ASKS.has(row.kind) ? "Your answer" : "Your message";
  const verb = denies ? NAMES.deny : reply;
  const sending = pending && label === verb;
  const reasoning = denies && boxed;
  const isFixed = sending || (sent && unsent === "nothing");

  useEffect(() => {
    if (!ended) drafts.follow(row);
  }, [drafts, ended, row]);
  useEffect(() => {
    if (boxed && !ended) drafts.takeUp(row.id);
  }, [boxed, drafts, ended, row.id]);
  // A box that goes takes its focus with it, and not every browser says so.
  useEffect(() => (boxed ? () => drafts.leave(row.id) : undefined), [boxed, drafts, row.id]);
  // What had focus may go as the row says it is over: a button it no longer offers.
  useLayoutEffect(() => {
    if ((over || ended) && holdsFocus.current && document.activeElement === document.body) {
      card.current?.focus();
    }
  }, [over, ended]);
  const project = useProjectName()(row.project);
  const notice = row.source === "notice";

  const lead = DRAWN.find(offers);
  const variantOf = (action: Action) =>
    page !== undefined ? "quiet" : action === lead ? "primary" : "secondary";
  const { agentId } = row;
  const { showAnswers } = usePageLayout();
  const openPage = (asked: AskedPageRow) => {
    showAnswers(true);
    navigate({ name: "notebook-file", path: placeOf(asked) });
  };
  const open = agentId === null ? undefined : () => navigate({ name: "agent", id: agentId });
  const whereId = useId();
  const taskId = useId();
  const noId = useId();
  const no = row.refusesAt === null || ended ? null : becomesNo(row.refusesAt, now);
  const where = [
    project,
    row.agentShortLabel === null ? null : <AgentLabel key="agent" label={row.agentShortLabel} />,
  ].filter((part) => part !== null);
  const described = [
    where.length === 0 ? [] : whereId,
    task === undefined ? [] : taskId,
    no === null ? [] : noId,
  ]
    .flat()
    .join(" ");

  const decide = (decision: ApprovalDecision) => (key: string) =>
    actions.answer(row.id, decision, key);
  /** Focuses the first control of the question `at` that `first` names, or the first of any. */
  const focusOn = (at: number, first?: string) => {
    const within = several ? card.current?.querySelector(`[data-question="${at}"]`) : card.current;
    const any = ".need-choices input, textarea";
    const control =
      (first !== undefined && within?.querySelector(first)) || within?.querySelector(any);
    if (control instanceof HTMLElement) control.focus();
  };
  const write = () => {
    // Drawn at once, so the press that asked for the box can focus it: a phone's keyboard opens
    // only then.
    flushSync(() => setReplying(true));
    focusOn(questionFor(answers, null), "textarea");
  };
  const press: Readonly<Record<Action, () => void>> = {
    allow: () => act(NAMES.allow, decide("allow")),
    deny: () => act(NAMES.deny, decide("deny")),
    reply: write,
    resend: () => act(NAMES.resend, (key) => actions.resend(row.id, key)),
    dismiss: () => {
      // A press that moves no focus, as a screen reader's, would leave it in the box.
      if (isBox(document.activeElement)) card.current?.focus();
      act(NAMES.dismiss, async (key) => {
        await (notice ? actions.dismissNotice(row.id, key) : actions.dismiss(row.id, key));
        drafts.dismiss(row.id);
      });
    },
  };
  const inPlace = (event: { pointerType: string }) =>
    !POINTED.has(event.pointerType) || !early(row.id);
  const onPress = (action: Action) => (event: { pointerType: string }) => {
    if (inPlace(event)) press[action]();
  };
  const button = (action: Exclude<Action, "reply">) => (
    <Button
      variant={action === "dismiss" && boxed ? "quiet" : variantOf(action)}
      isPending={pending && label === NAMES[action]}
      isDisabled={pending && label !== NAMES[action]}
      onPress={onPress(action)}
    >
      {NAMES[action]}
    </Button>
  );
  /** Beside what answers the question itself, dismissing it comes last. */
  const isLast = boxed || page !== undefined;
  const toPage = (asked: AskedPageRow) => (
    <Button
      variant={boxed ? "quiet" : "primary"}
      onPress={(event) => {
        if (inPlace(event)) openPage(asked);
      }}
    >
      Open the page
    </Button>
  );
  const sendWords = async (key: string) => {
    if (denies) {
      drafts.denied(row, text, await actions.deny(row.id, text, key));
      return;
    }
    const parts = row.kind === "question" && questions.length > 0 ? partsOf(answers) : undefined;
    await actions.reply(row.id, answer, key, parts);
    drafts.land(row, text, picks, draft?.more);
  };
  const send = () =>
    act(
      verb,
      async (key) => {
        try {
          await sendWords(key);
        } catch (error) {
          if (!saidNo(error)) drafts.doubt(row.id);
          throw error;
        }
      },
      <>
        It isn't known whether {denies ? "your denial" : reply.toLowerCase()} reached {whose(row)}.
      </>,
    );
  const canSend = boxed && !over && !pending && answers.every(isAnswer);
  const cancel = () => {
    setReplying(false);
    drafts.putAway(row.id);
    card.current?.focus();
  };
  const onFocus = ({ target }: FocusEvent) => {
    holdsFocus.current = true;
    if (isBox(target)) drafts.enter(row);
  };
  // The window losing focus leaves the element its own, to have back with the window's.
  const onBlur = ({ target, relatedTarget: next }: FocusEvent) => {
    if (document.activeElement === target) return;
    holdsFocus.current = false;
    // A closed card with an empty box goes as focus leaves it, but not under a press of a button
    // of its own, which would then do nothing.
    const toButton = next !== card.current && card.current?.contains(next) === true;
    if (!over || !(toButton || pressing.current !== null)) drafts.leave(row.id);
  };
  // Not every browser gives a pressed button focus, and a touch takes it from the box only after
  // the finger lifts, so a press lasts until its click. One that ends in none lasts to the next.
  const onPointerDown = () => {
    const held = new AbortController();
    pressing.current = held;
    const end = () => {
      held.abort();
      // After the click has pressed its button.
      setTimeout(() => {
        if (pressing.current !== held) return;
        pressing.current = null;
        if (card.current?.contains(document.activeElement) !== true) drafts.leave(row.id);
      });
    };
    const heard = { capture: true, signal: held.signal };
    for (const last of ["click", "pointercancel", "pointerdown"]) {
      document.addEventListener(last, end, heard);
    }
  };
  /** Picks the answer the key at `key` of `PICKS` stands for, if there is one to pick now. */
  const pickBy = (key: number, from: HTMLElement): (() => void) | undefined => {
    const focused = from.closest<HTMLElement>("[data-question]")?.dataset["question"];
    const at = questionFor(answers, focused === undefined ? null : Number(focused));
    const ask = questions[at];
    const choice = ask?.options[key];
    if (!takesWords || ask === undefined || choice === undefined) return undefined;
    return () => {
      const next = answers.map((one, place) =>
        place === at ? { ...one, picks: pickedAfter(ask, one.picks, choice.label) } : one,
      );
      // Drawn at once, as Send takes no focus while there is nothing to send.
      flushSync(() => drafts.pick(row, next[at]?.picks ?? [], at));
      const following = nextOpen(next, at);
      const goesOn = next[at]?.picks.length !== 0 && !(several && ask.many);
      if (several && !goesOn) focusOn(at);
      else if (following === null) sender.current?.focus();
      else if (several) focusOn(following);
      else card.current?.focus();
    };
  };
  const onKeyDown = (event: KeyboardEvent) => {
    const { key, target, currentTarget } = event;
    if (!alone(event) || !(target instanceof HTMLElement)) return;
    if (key === "Escape" && isBox(target)) {
      event.preventDefault();
      card.current?.focus();
      return;
    }
    if (typesText(target)) return;
    if (key === "Enter" && target === currentTarget && open !== undefined) {
      event.preventDefault();
      // Held on from what sent the answer of the row before, it would go on into the terminal.
      if (!event.repeat) open();
      return;
    }
    const pick = pickBy(PICKS.indexOf(key), target);
    if (pick !== undefined) {
      if (event.repeat || pending) return;
      event.preventDefault();
      pick();
      return;
    }
    const action = Object.hasOwn(KEYS, key) ? KEYS[key]?.find(offers) : undefined;
    if (action === undefined || event.repeat || pending || reasoning) return;
    if (target.closest("[data-reply]") !== null) return;
    event.preventDefault();
    press[action]();
  };

  return (
    <li
      ref={card}
      className="need"
      data-choices={questions.some(({ options }) => options.length > 0) || several || undefined}
      data-need={row.id}
      data-page={page !== undefined || undefined}
      aria-label={`${row.label}: ${titleOf(row)}`}
      aria-describedby={described === "" ? undefined : described}
      tabIndex={-1}
      onFocus={onFocus}
      onBlur={onBlur}
      onPointerDownCapture={onPointerDown}
      // From the card itself, a reason's button would be a Deny pressed out of its sight.
      onKeyDownCapture={(event) =>
        sendOn(event, canSend && (!denies || isBox(event.target)) ? send : null)
      }
      onKeyDown={onKeyDown}
    >
      <p className="need-meta">
        <StatusChip tone={row.tone} label={row.label} />
        {where.length > 0 && (
          <span className="need-where" id={whereId}>
            {dotted(where)}
          </span>
        )}
        {row.agentPlace === "elsewhere" && <RemoteTag />}
        <span className="need-waited">{waited(row.openedAt, now)}</span>
      </p>
      {!several && <Said row={row} />}
      {task !== undefined && (
        <p className="need-task" id={taskId}>
          Task{" "}
          <RouteLink to={taskRoute(task.taskId, task.shortId)} className="task-link">
            <bdi>{taskName(task)}</bdi>
          </RouteLink>
        </p>
      )}
      {OF_PLUGINS.has(row.kind) && (
        <p className="need-task">
          <RouteLink to={{ name: "settings", at: "plugins" }} className="task-link">
            Plugins in Settings
          </RouteLink>
        </p>
      )}
      <Detail row={row} />
      <Claim row={row} />
      <Note row={row} />
      {no !== null && (
        <p className="need-note" id={noId}>
          {no}
        </p>
      )}
      <CutShort row={row} />
      {page !== undefined && <PageCard page={page} />}
      {(boxed || questions.length > 0) &&
        answers.map((answered, at) => (
          <Question
            // An item's questions never change places, and have no id of their own.
            key={at}
            ask={questions[at]}
            at={at}
            several={several}
            name={titleOf(row)}
            answered={answered}
            label={
              several || row.agentLabel === null ? (
                reply
              ) : (
                <>
                  {reply} to <AgentLabel label={row.agentLabel} />
                </>
              )
            }
            maxLength={denies ? REASON_MAX : wordsMax(questions, answers, at)}
            boxed={boxed}
            isDisabled={!takesWords || isFixed}
            isFixed={isFixed}
            onPick={(next) => {
              if (!early(row.id)) drafts.pick(row, next, at);
            }}
            onWrite={(words) => drafts.write(row, words, at)}
          />
        ))}
      {over && (
        <p className="need-over" role="alert">
          {ended ? (
            <EndedWhy id={row.id} outcome={outcome} unsent={unsent} denies={denies} />
          ) : (
            whyOver(false, outcome, unsent, denies)
          )}
        </p>
      )}
      {(boxed || DRAWN.some(offers) || open !== undefined) && (
        <div className="need-actions">
          {page !== undefined && !boxed && toPage(page)}
          {offers("allow") && !reasoning && button("allow")}
          {offers("deny") && !reasoning && button("deny")}
          {denies && offers("deny") && !boxed && (
            <Button
              variant="quiet"
              isDisabled={pending}
              onPress={(event) => {
                if (inPlace(event)) write();
              }}
            >
              Deny with a reason
            </Button>
          )}
          {offers("reply") && !boxed && (
            <Button variant={variantOf("reply")} isDisabled={pending} onPress={onPress("reply")}>
              {row.kind === "undeliverable" ? "Reply with new text" : "Reply"}
            </Button>
          )}
          {boxed && !over && (
            <Button
              ref={sender}
              {...SENDS}
              data-reply=""
              variant={
                denies || lead === undefined || page !== undefined ? "primary" : variantOf("reply")
              }
              isPending={sending}
              isDisabled={!sending && !canSend}
              onPress={(event) => {
                if (inPlace(event)) send();
              }}
            >
              {denies ? NAMES.deny : "Send"}
            </Button>
          )}
          {several && boxed && !over && (
            <span className="need-left" role="status">
              {leftOpen(answers)}
            </span>
          )}
          {boxed && !over && !asks && (
            <Button data-reply="" variant="quiet" isDisabled={pending} onPress={cancel}>
              Cancel
            </Button>
          )}
          {page !== undefined && boxed && toPage(page)}
          {over && unsent !== "nothing" && <CopyWords text={answer} />}
          {offers("resend") && button("resend")}
          {offers("dismiss") && !isLast && button("dismiss")}
          {open !== undefined && (
            <Button
              variant="quiet"
              aria-label={`Open terminal, ${row.agentLabel === null ? quoted(row) : saidAgent(row.agentLabel)}`}
              onPress={open}
            >
              Open terminal
            </Button>
          )}
          {offers("dismiss") && isLast && button("dismiss")}
          {over && ended && unsent !== "nothing" && (
            <Button
              data-reply=""
              variant="quiet"
              onPress={(event) => {
                if (inPlace(event)) drafts.discard(row.id);
              }}
            >
              Discard
            </Button>
          )}
        </div>
      )}
    </li>
  );
});

/** The parts there are, as one line. */
const dotted = (parts: readonly ReactNode[]) =>
  parts.map((part, at) => (
    // A row's parts never change places, and have no id of their own.
    <Fragment key={at}>
      {at > 0 && " \u00b7 "}
      {part}
    </Fragment>
  ));

/**
 * A closed row: how it closed, and what it was; and an undo where the daemon says its viewer may
 * open it again, as after a dismissal, pending until the row leaves the closed rows.
 */
export const ClosedRowView = memo(function ClosedRowView({
  row,
  now,
}: {
  row: NeedRow;
  now: number;
}) {
  const actions = useNeedActions();
  const project = useProjectName()(row.project);
  const { act, pending } = useAttempt(row, actions);
  return (
    <li className="need-closed" data-closed={row.id}>
      {row.closeText !== null && (
        <b className="need-closed-how" data-unanswered={row.unanswered || undefined}>
          {`${row.unanswered ? "\u2013" : "\u2713"} ${row.closeText}`}
        </b>
      )}
      <span className="need-closed-what">
        <SaidOnce row={row} />
      </span>
      <span className="need-closed-where">
        {dotted(
          [
            project,
            row.agentShortLabel === null ? null : (
              <AgentLabel key="agent" label={row.agentShortLabel} />
            ),
            row.closedAt === null ? null : ago(row.closedAt, now),
          ].filter((part) => part !== null),
        )}
      </span>
      {row.reopenable && (
        <Button
          variant="quiet"
          size="sm"
          aria-label={`Undo: ${row.closeText ?? "closed"}, ${titleOf(row)}`}
          isPending={pending}
          onPress={() => act("Undo", (key) => actions.reopen(row.id, key))}
        >
          Undo
        </Button>
      )}
    </li>
  );
});
