// @vitest-environment happy-dom
import {
  type AgentMessage,
  type AwayMessage,
  type ObservedRow,
  agentLabelCases,
} from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { type AgentMessages, type MailedAgent, type Sight, useAgentMail } from "./agent-mail.ts";
import { agentLabel } from "./agent-name.tsx";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const ME = wireId("agent", 1);
const LEAD = wireId("agent", 2);
const OLD = wireId("agent", 3);

const at = (second: number) => `2026-12-20T10:00:${String(second).padStart(2, "0")}.000Z`;

/** The `n`th message in the mailbox, sent at second `n`, from the lead unless `over` says. */
const mail = (n: number, over: Partial<AgentMessage> = {}): AgentMessage => ({
  id: wireId("msg", n),
  sender: { kind: "agent", agentId: LEAD },
  to: ME,
  text: `mail ${n}`,
  state: "seen",
  sentAt: at(n),
  settledAt: at(n),
  ...over,
});

/** The `n`th message sent to an agent of another computer, at second `n`. */
const away = (n: number, over: Partial<AwayMessage> = {}): AwayMessage => ({
  id: wireId("msg", n),
  on: "mac",
  to: "bob",
  text: `away ${n}`,
  state: "waiting",
  sentAt: at(n),
  ...over,
});

/** The `n`th SendMessage, passed at second `n`. */
const observed = (n: number, accepted = true): ObservedRow => ({
  id: wireId("obs", n),
  direction: "sent",
  otherId: LEAD,
  otherLabel: "@lark-lead",
  summary: `observed ${n}`,
  accepted,
  at: at(n),
});

const agent = (over: Partial<MailedAgent> = {}, id = ME): MailedAgent => ({
  card: { id, state: "running" },
  live: null,
  messageCount: 0,
  ...over,
});

const FLEET = {
  fields: { liveCount: 1 },
  lists: {
    groups: [],
    agents: [
      {
        id: LEAD,
        label: "@lark-lead",
        name: "lark-lead",
        project: "lark",
        harness: "claude-code",
        state: "running",
        activity: null,
        contextUsedPercent: null,
        background: null,
        model: null,
        headline: null,
        labels: {},
        needsYou: false,
        shells: { total: 0, busy: 0 },
        pinned: false,
        startOverdueAt: null,
        startPhase: null,
        remote: false,
        stateChangedAt: at(0),
      },
    ],
  },
};

const CARD = {
  id: OLD,
  name: "lark-old",
  environmentId: wireId("env", 1),
  harness: "claude-code",
  project: "lark",
  cwd: "/srv",
  state: "closed",
  terminalId: wireId("term", 1),
  terminalState: "running",
  generation: 3,
  externalRef: null,
  exit: null,
  theme: "dark",
  themes: ["dark"],
  attachCommand: null,
  commands: ["close"],
  resumable: true,
  canOpenShell: true,
  launchedBy: null,
  launchedByLabel: null,
  headline: null,
  needsRestart: null,
  model: null,
  compactWindowTokens: null,
  permissionMode: null,
  launcher: null,
  labels: {},
  promptChanged: false,
  remote: null,
  startRequestedAt: null,
  starting: null,
  lastStartedAt: null,
};

const NEVER_MS = 600_000;

const wait = (ms: number) => act(() => new Promise((resolve) => setTimeout(resolve, ms)));

/** The messages of an agent, over a client whose mailbox holds what `reply` gives for its path. */
async function reading(
  reply: (path: string) => unknown,
  { everyMs = NEVER_MS, isShown = true } = {},
) {
  const fake = fakeSubjects(reply, () => ({ body: FLEET }));
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: AgentMessages[] = [];
  const page = { isShown, listeners: new Set<() => void>() };
  const sight: Sight = {
    shown: () => page.isShown,
    onShown: (listener) => {
      page.listeners.add(listener);
      return () => page.listeners.delete(listener);
    },
  };
  const Probe = ({ of, isGone }: { of: MailedAgent; isGone: boolean }) => {
    seen.push(useAgentMail(of, isGone, sight, everyMs));
    return null;
  };
  const draw = (of: MailedAgent | null, isGone = false) =>
    act(async () =>
      root.render(createElement(fake.Provide, null, of && createElement(Probe, { of, isGone }))),
    );
  await draw(agent());
  /** Whose mailbox each read was of. */
  const reads = () =>
    fake.sent.flatMap((s) =>
      s.type === "get" && s.path.endsWith("/messages") ? [s.path.split("/")[3]] : [],
    );
  const show = () => {
    page.isShown = true;
    for (const listener of page.listeners) listener();
  };
  return { fake, draw, reads, page, show, last: () => seen.at(-1) };
}

/** A page of `messages`, given the oldest first, with `next` after it. */
type AnyMessage = AgentMessage | ObservedRow | AwayMessage;

const wentOf = (message: AnyMessage) => {
  if ("on" in message) return "away";
  return "to" in message ? "mailed" : "observed";
};

const pageOf = (messages: readonly AnyMessage[], next: number | null = null) => ({
  messages: messages.map((message) => ({ went: wentOf(message), message })).toReversed(),
  count: messages.length,
  next,
});

/** What a read of the messages asks for beside whose they are. */
const queryOf = (path: string) => path.split("/messages").at(-1) ?? "";

const holding =
  (...messages: AnyMessage[]) =>
  () =>
    pageOf(messages);

const from = (n: number, agentId: string) => mail(n, { sender: { kind: "agent", agentId } });

/** A daemon whose mailbox is `held`, and which knows of the one agent that has ended. */
const withCard = (held: readonly AgentMessage[]) => (path: string) => {
  if (path.endsWith("/messages")) return pageOf(held);
  if (path.endsWith(OLD)) return { at: 1, body: { fields: {}, lists: { agent: [CARD] } } };
  throw Object.assign(new Error(), { problem: { code: "not_found" } });
};

/** The same, but which can't be reached the first time it is asked for that agent. */
const withLateCard = (held: readonly AgentMessage[]) => {
  const answer = withCard(held);
  const failures = [new Error("no answer")];
  return (path: string) => {
    const failure = path.endsWith(OLD) ? failures.pop() : undefined;
    return failure === undefined ? answer(path) : Promise.reject(failure);
  };
};

const cardReads = ({ sent }: ReturnType<typeof fakeSubjects>) =>
  sent.filter((s) => s.type === "get" && s.path.startsWith("/v1/views/")).length;

/** A daemon that answers for the mailbox of `ME` alone, and never for another's. */
const onlyMine = (path: string) =>
  path === `/v1/agents/${ME}/messages` ? pageOf([mail(1)]) : new Promise(() => undefined);

const summaries = (read: AgentMessages | undefined) => read?.messages.map((m) => m.summary);

describe("useAgentMail", () => {
  it("lists what went through Bazhen and by SendMessage as one, the newest first", async () => {
    const { last } = await reading(holding(mail(1), observed(2), mail(3), observed(4), mail(5)));
    expect([summaries(last()), last()?.count, last()?.older]).toEqual([
      ["mail 5", "observed 4", "mail 3", "observed 2", "mail 1"],
      5,
      "none",
    ]);
  });

  it("lists what the person answered or sent as from you, in the words they typed", async () => {
    const { last } = await reading(
      holding(mail(1), mail(2, { sender: { kind: "human" }, text: "ok" })),
    );
    const listed = last()?.messages.map((m) => [m.direction, m.otherLabel, m.summary]);
    expect([listed?.[0], last()?.count]).toEqual([["received", "you", "ok"], 2]);
  });

  it("says which were sent by SendMessage and which answered in Needs you, and gives the rest whole", async () => {
    const answers = wireId("attn", 1);
    const human = { kind: "human" } as const;
    const { last } = await reading(
      holding(
        mail(1, { text: "a\nb" }),
        mail(2, { sender: human, answers }),
        mail(3, { sender: human }),
        observed(4),
      ),
    );
    expect(last()?.messages.map((m) => [m.via, m.text])).toEqual([
      ["SendMessage", null],
      [null, "mail 3"],
      ["Needs you", "mail 2"],
      [null, "a\nb"],
    ]);
  });

  it("says who each message is with: another agent, Bazhen, or itself", async () => {
    const own = { kind: "agent", agentId: ME } as const;
    const { last } = await reading(
      holding(
        mail(1),
        mail(2, { sender: own, to: LEAD }),
        mail(3, { sender: { kind: "bazhen" } }),
        mail(4, { sender: own }),
      ),
    );
    const who = last()?.messages.map(({ direction, otherLabel }) => [direction, otherLabel]);
    expect(who?.slice(1)).toEqual([
      ["received", "Bazhen"],
      ["sent", "@lark-lead"],
      ["received", "@lark-lead"],
    ]);
    expect(who?.[0]?.[0]).toBe("to-itself");
  });

  it("names an agent that has ended by its card, asked for once, and by its id if it has none", async () => {
    const held = [from(1, OLD), from(2, OLD)];
    const { fake, last } = await reading(withCard(held));
    held.push(from(3, wireId("agent", 4)));
    await act(async () => fake.up());
    expect([last()?.messages.map((m) => m.otherLabel), cardReads(fake)]).toEqual([
      ["000004", "@lark-old (000003)", "@lark-old (000003)"],
      2,
    ]);
  });

  it("says which messages were refused, weren't delivered, or still wait", async () => {
    const states = [
      "queued",
      "offered",
      "emitted",
      "queued_in_codex",
      "seen",
      "delivered",
      "undeliverable",
    ] as const;
    const mailed = states.map((state, n) => mail(n, { state }));
    const { last } = await reading(holding(...mailed, observed(8), observed(9, false)));
    expect(last()?.messages.map((m) => m.trouble)).toEqual([
      "refused",
      null,
      "undelivered",
      null,
      null,
      "waiting",
      "waiting",
      "waiting",
      "waiting",
    ]);
  });

  it("says who on which computer a message is from or for, by its short id where it has no name", async () => {
    const there = { kind: "away", computer: wireId("host", 1), on: "mac", agentId: OLD } as const;
    const { last } = await reading(
      holding(
        mail(1, { sender: { ...there, name: "bob" } }),
        mail(2, { sender: there }),
        away(3),
        away(4, { to: OLD, on: "laptop" }),
      ),
    );
    expect(last()?.messages.map((m) => [m.direction, m.otherLabel])).toEqual([
      ["sent", "000003 on laptop"],
      ["sent", "@bob on mac"],
      ["received", "000003 on mac"],
      ["received", "@bob on mac"],
    ]);
  });

  it("says where a message to another computer is, and why one wasn't taken", async () => {
    const states = ["waiting", "arrived", "read", "delivered", "gone"] as const;
    const sent = states.map((state, n) => away(n, { state }));
    const { last } = await reading(
      holding(...sent, away(5, { state: "refused", refused: "no_mail" })),
    );
    expect(last()?.messages.map((m) => [m.trouble, m.untaken])).toEqual([
      ["undelivered", "no_mail"],
      ["undelivered", "agent_gone"],
      [null, null],
      [null, null],
      ["unread-there", null],
      ["waits-here", null],
    ]);
  });

  it("gives a message's first line alone, cut at 120 characters, and says where there was more", async () => {
    const { last } = await reading(
      holding(
        mail(1, { text: "👍".repeat(130) }),
        mail(2, { text: "\n\n  The plan \nis long" }),
        mail(3, { text: " Done.\n" }),
      ),
    );
    expect(summaries(last())).toEqual(["Done.", "The plan…", `${"👍".repeat(120)}…`]);
  });

  it("keeps the full stop a first line ends with apart from what says there is more", async () => {
    const { last } = await reading(holding(mail(1, { text: "Done.\nNow the docs." })));
    expect(summaries(last())).toEqual(["Done. …"]);
  });

  it("asks again for a name it couldn't read, once the daemon is reached", async () => {
    const { fake, last } = await reading(withLateCard([from(1, OLD)]));
    const before = last()?.messages[0]?.otherLabel;
    await act(async () => fake.up());
    expect([before, last()?.messages[0]?.otherLabel]).toEqual(["000003", "@lark-old (000003)"]);
  });

  it("reads older messages as they are asked for, until there are none, and keeps them", async () => {
    const pages: Record<string, unknown> = {
      "": { ...pageOf([mail(3), observed(4)], 30), count: 4 },
      "?before=30": { ...pageOf([observed(1), mail(2)]), count: 4 },
    };
    const { fake, last } = await reading((path) => pages[queryOf(path)]);
    const seen = [[summaries(last()), last()?.older]];
    await act(async () => last()?.onOlder());
    seen.push([summaries(last()), last()?.older]);
    await act(async () => fake.up());
    seen.push([summaries(last()), last()?.older]);
    const all = ["observed 4", "mail 3", "mail 2", "observed 1"];
    expect([seen, last()?.count]).toEqual([
      [
        [all.slice(0, 2), "idle"],
        [all, "none"],
        [all, "none"],
      ],
      4,
    ]);
  });

  it("reads again as its view counts another message sent with SendMessage", async () => {
    const { draw, reads } = await reading(holding());
    await draw(agent({ messageCount: 1 }));
    expect(reads().length).toBe(2);
  });

  it("reads again as the agent starts or stops work, the daemon is reached, and the page is shown", async () => {
    const { fake, draw, reads, show } = await reading(holding());
    const counts = [reads().length];
    const activity = {
      value: "working",
      source: "native",
      confidence: 1,
      observedAt: at(1),
    } as const;
    await draw(
      agent({ live: { id: ME, activity, usage: null, listening: true, background: null } }),
    );
    counts.push(reads().length);
    await act(async () => fake.up());
    counts.push(reads().length);
    await act(async () => show());
    counts.push(reads().length);
    expect(counts).toEqual([1, 2, 3, 4]);
  });

  it("shows a message that arrives while it is open, with nothing else to say so", async () => {
    const held = [mail(1)];
    const { last } = await reading(() => pageOf(held), { everyMs: 5 });
    held.push(mail(2));
    await wait(60);
    expect(summaries(last())).toEqual(["mail 2", "mail 1"]);
  });

  it("waits for a slow answer rather than ask again over it", async () => {
    const { reads, fake } = await reading(() => new Promise(() => undefined), { everyMs: 5 });
    await wait(60);
    expect([reads().length, fake.reads[0]?.signal?.aborted]).toEqual([1, false]);
  });

  it("stops reading once Details is closed", async () => {
    const { draw, reads, fake, page } = await reading(holding(), { everyMs: 5 });
    await draw(null);
    const before = reads().length;
    await act(async () => fake.up());
    await wait(60);
    expect([reads().length - before, page.listeners.size]).toEqual([0, 0]);
  });

  it("drops the read under way as Details closes", async () => {
    const { draw, fake } = await reading(() => new Promise(() => undefined));
    await draw(null);
    expect(fake.reads[0]?.signal?.aborted).toBe(true);
  });

  it("reads only the mailbox of the agent shown once that changes, and shows none of the last's", async () => {
    const { draw, reads, last } = await reading(onlyMine, { everyMs: 5 });
    const before = summaries(last());
    await draw(agent({}, LEAD));
    const since = reads().length;
    await wait(60);
    expect([before, summaries(last()), last()?.isReading]).toEqual([["mail 1"], [], true]);
    expect([reads().at(-1), reads().slice(since)]).toEqual([LEAD, []]);
  });

  it("reads nothing while the page is hidden, before it is first shown or after", async () => {
    const { reads, page, show } = await reading(holding(), { everyMs: 5, isShown: false });
    await wait(60);
    const hidden = reads().length;
    await act(async () => show());
    page.isShown = false;
    const shown = reads().length;
    await wait(60);
    expect([hidden, shown > 0, reads().length - shown]).toEqual([0, true, 0]);
  });

  it("reads nothing of an agent that is gone, and keeps what it had", async () => {
    const { draw, reads, last } = await reading(holding(mail(1)), { everyMs: 5 });
    await draw(agent(), true);
    const before = reads().length;
    await wait(60);
    expect([reads().length - before, summaries(last())]).toEqual([0, ["mail 1"]]);
  });

  it("keeps what it read when a later read fails, says why, and clears that once one works", async () => {
    const no = new Error("no");
    const replies = [holding(mail(1)), () => Promise.reject(no), holding(mail(1), mail(2))];
    const { fake, last } = await reading(() => replies.shift()?.());
    const seen = [[summaries(last()), last()?.failed]];
    for (const _ of [1, 2]) {
      await act(async () => fake.up());
      seen.push([summaries(last()), last()?.failed]);
    }
    expect(seen).toEqual([
      [["mail 1"], null],
      [["mail 1"], "no"],
      [["mail 2", "mail 1"], null],
    ]);
  });
});

describe("agentLabel", () => {
  it("calls an agent what the daemon's views do", () => {
    const cases = agentLabelCases();
    expect(cases.map((one) => agentLabel(one, one.ended))).toEqual(cases.map((one) => one.label));
  });
});
