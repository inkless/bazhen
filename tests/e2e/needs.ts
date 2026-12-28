import { expect, type Page, type WebSocketRoute } from "@playwright/test";
import { agentToken, postHook } from "../support/hooks.ts";
import { sessionOf, socketCall } from "./daemons.ts";

/** An open row of the daemon's `needs_you` view, as its owner reads it over the socket. */
export interface OpenNeed {
  readonly id: string;
  readonly summary: string;
  /** An approval's command, as its detail gives it; null where the row's detail has none. */
  readonly command: string | null;
}

/** The open rows of the daemon at `home`, in the view's own order. */
export async function openNeeds(home: string): Promise<OpenNeed[]> {
  const view = await socketCall(home, "GET", "/v1/views/needs_you");
  const lists: unknown = Reflect.get(Object(Reflect.get(Object(view), "body")), "lists");
  const open: unknown = Reflect.get(Object(lists), "open");
  return (Array.isArray(open) ? open : []).map((row: unknown) => {
    const command: unknown = Reflect.get(Object(Reflect.get(Object(row), "detail")), "command");
    return {
      id: String(Reflect.get(Object(row), "id")),
      summary: String(Reflect.get(Object(row), "summary")),
      command: typeof command === "string" ? command : null,
    };
  });
}

/** The open row whose summary names `text`, once the daemon has opened it. */
async function opened(home: string, text: string): Promise<OpenNeed> {
  let found: OpenNeed | undefined;
  await expect
    .poll(async () => {
      found = (await openNeeds(home)).find((row) => row.summary.includes(text));
      return found !== undefined;
    }, `the daemon opens a row naming ${text}`)
    .toBe(true);
  if (found === undefined) throw new Error(`no open row names ${text}`);
  return found;
}

/** An approval the daemon holds open: its row, and the decision the agent is released with. */
export interface HeldApproval extends OpenNeed {
  /** `allow` or `deny`, as the hook's output said; null if the hook was dropped or failed. */
  readonly decision: Promise<string | null>;
  /** The message the hook's output gave the agent with it; null where it gave none. */
  readonly message: Promise<string | null>;
}

const dropping = new Set<AbortController>();

/** The `field` of the decision in Claude Code's `PermissionRequest` output, or null for none. */
function decisionIn(stdout: string, field: "behavior" | "message"): string | null {
  const output: unknown = JSON.parse(stdout === "" ? "null" : stdout);
  const said: unknown = Reflect.get(
    Object(Reflect.get(Object(Reflect.get(Object(output), "hookSpecificOutput")), "decision")),
    field,
  );
  return typeof said === "string" ? said : null;
}

/**
 * Asks the person, as the agent's Claude Code does, to let it run `command`, and answers once the
 * daemon holds the approval open. The hook stays in flight until it's answered, or until
 * {@link dropRaised}.
 */
export async function raiseApproval(
  home: string,
  agentId: string,
  command: string,
): Promise<HeldApproval> {
  const controller = new AbortController();
  dropping.add(controller);
  const sessionId = await sessionOf(home, agentId);
  const stdout = postHook(
    home,
    agentId,
    "PermissionRequest",
    {
      session_id: sessionId,
      hook_event_name: "PermissionRequest",
      tool_name: "Bash",
      tool_input: { command },
    },
    controller.signal,
  ).then(
    (output) => output.stdout,
    () => "",
  );
  const decision = stdout.then((said) => decisionIn(said, "behavior"));
  const message = stdout.then((said) => decisionIn(said, "message"));
  return { ...(await opened(home, command)), decision, message };
}

/**
 * Asks the person `question`, as the agent's Claude Code does: a question it asks in its own
 * terminal, which the daemon only shows. Answers once the daemon has it open.
 */
export async function raiseQuestion(
  home: string,
  agentId: string,
  question: string,
): Promise<OpenNeed> {
  await postHook(home, agentId, "PermissionRequest", {
    session_id: await sessionOf(home, agentId),
    hook_event_name: "PermissionRequest",
    tool_name: "AskUserQuestion",
    tool_input: { questions: [{ question }] },
  });
  return opened(home, question);
}

/** One question as Claude Code asks it, with the answers it offers. */
interface AskedAtOnce {
  readonly question: string;
  readonly multiSelect: boolean;
  readonly options: readonly { readonly label: string; readonly description: string }[];
}

/**
 * Asks the person `questions` at once, as the agent's Claude Code does, and answers once the daemon
 * holds them open. `answers` is what the hook gives Claude Code, by question; it stays in flight
 * until then, or until {@link dropRaised}.
 */
export async function raiseQuestions(
  home: string,
  agentId: string,
  questions: readonly AskedAtOnce[],
): Promise<OpenNeed & { readonly answers: Promise<unknown> }> {
  const controller = new AbortController();
  dropping.add(controller);
  const answers = postHook(
    home,
    agentId,
    "PermissionRequest",
    {
      session_id: await sessionOf(home, agentId),
      hook_event_name: "PermissionRequest",
      tool_name: "AskUserQuestion",
      tool_input: { questions },
    },
    controller.signal,
  ).then(
    ({ stdout }) => {
      const said: { hookSpecificOutput?: { decision?: { updatedInput?: { answers?: unknown } } } } =
        JSON.parse(stdout);
      return said.hookSpecificOutput?.decision?.updatedInput?.answers;
    },
    () => undefined,
  );
  return { ...(await opened(home, questions[0]?.question ?? "")), answers };
}

/** Asks the person, as the agent's `bazhen inbox escalate` does, `options` being its `--option`s. */
export async function escalate(
  home: string,
  agentId: string,
  summary: string,
  options: readonly string[],
): Promise<OpenNeed> {
  await socketCall(
    home,
    "POST",
    "/v1/escalations",
    { idempotencyKey: crypto.randomUUID(), summary, options },
    { "bazhen-agent-id": agentId, "bazhen-agent-token": agentToken(home, agentId) },
  );
  return opened(home, summary);
}

/**
 * Fails the agent's turn with `error`, as its Claude Code says a turn ended on an API error: an
 * item the person may dismiss. Answers once the daemon has it open.
 */
export async function failTurn(home: string, agentId: string, error: string): Promise<OpenNeed> {
  await postHook(home, agentId, "StopFailure", {
    session_id: await sessionOf(home, agentId),
    hook_event_name: "StopFailure",
    error,
  });
  return opened(home, error);
}

/** Drops every approval still held, as an agent whose hook client exits does. */
export function dropRaised(): void {
  for (const controller of dropping) controller.abort();
  dropping.clear();
}

/** Answers an approval over the socket, as the owner on this machine may. */
export const answerOnSocket = (home: string, id: string, decision: "allow" | "deny") =>
  socketCall(home, "POST", `/v1/attention/${id}/answer`, {
    idempotencyKey: crypto.randomUUID(),
    decision,
  });

/** What the page's title says with `count` open: the browser's badge. */
export const badged = (count: number) => (count > 0 ? `(${count}) Bazhen` : "Bazhen");

/**
 * The page's views socket, passed through to the daemon, with ways to stop it. `hold` keeps what
 * the daemon sends from the page until `release`; `cut` closes the socket and refuses the page's
 * reconnects until `restore`, as a machine asleep would.
 */
export interface ViewsLine {
  /** Resolves once the daemon has sent the page the body of its `needs_you` view. */
  readonly bodied: Promise<void>;
  hold(): void;
  release(): void;
  cut(): Promise<void>;
  restore(): void;
}

/** A views frame's type, view and subscription, where it has them. */
function framed(message: string | Buffer): { type?: unknown; view?: unknown; sub?: unknown } {
  if (typeof message !== "string") return {};
  const frame: unknown = JSON.parse(message);
  return {
    type: Reflect.get(Object(frame), "type"),
    view: Reflect.get(Object(frame), "view"),
    sub: Reflect.get(Object(frame), "sub"),
  };
}

/** Routes the page's views socket through a {@link ViewsLine}; call before the page opens. */
export async function routeViews(page: Page): Promise<ViewsLine> {
  const bodied = Promise.withResolvers<void>();
  const open = new Set<WebSocketRoute>();
  const held: [WebSocketRoute, string | Buffer][] = [];
  let holding = false;
  let cutting = false;

  const needsYou = new Set<unknown>();
  await page.routeWebSocket(/\/v1\/views$/, (ws) => {
    if (cutting) {
      void ws.close();
      return;
    }
    open.add(ws);
    const server = ws.connectToServer();
    ws.onMessage((message) => {
      const frame = framed(message);
      if (frame.type === "open" && frame.view === "needs_you") needsYou.add(frame.sub);
      server.send(message);
    });
    server.onMessage((message) => {
      const frame = framed(message);
      if (frame.type === "view" && needsYou.has(frame.sub)) bodied.resolve();
      if (holding) held.push([ws, message]);
      else ws.send(message);
    });
    ws.onClose(() => {
      open.delete(ws);
      void server.close();
    });
    server.onClose(() => void ws.close());
  });

  return {
    bodied: bodied.promise,
    hold: () => {
      holding = true;
    },
    release: () => {
      holding = false;
      for (const [ws, message] of held.splice(0)) ws.send(message);
    },
    cut: async () => {
      cutting = true;
      await Promise.all([...open].map((ws) => ws.close()));
    },
    restore: () => {
      cutting = false;
    },
  };
}

/** A notification the page made, as the stand-in for `Notification` recorded it. */
export interface Made {
  readonly title: string;
  readonly body: string;
}

/**
 * Stands in for the browser's `Notification`, granted, recording each one made, and makes the
 * page's visibility the test's to set. Headless Chromium shows no notification and never hides a
 * page, so this is how a test sees either. Call before the page opens.
 */
export async function standInForNotifications(page: Page): Promise<void> {
  await page.addInitScript(STAND_IN);
}

/** The init script of {@link standInForNotifications}, as text: it runs in the page, not here. */
const STAND_IN = `(() => {
  const made = [];
  let visible = true;
  class StandIn extends EventTarget {
    static permission = "granted";
    static requestPermission() { return Promise.resolve("granted"); }
    constructor(title, options) {
      super();
      this.title = title;
      this.body = options?.body ?? "";
      this.options = options;
      this.pageTitle = document.title;
      made.push(this);
    }
    close() {}
  }
  Object.defineProperty(window, "Notification", { value: StandIn, configurable: true });
  Object.defineProperty(Document.prototype, "visibilityState", {
    get: () => (visible ? "visible" : "hidden"),
    configurable: true,
  });
  Object.defineProperty(Document.prototype, "hidden", { get: () => !visible, configurable: true });
  window.bazhenNotifications = {
    made: () => made.map(({ title, body }) => ({ title, body })),
    asMade: () =>
      JSON.stringify(made.map(({ title, options, pageTitle }) => ({ title, options, pageTitle }))),
    click: (index) => made[index]?.dispatchEvent(new Event("click")),
    show: (shown) => {
      visible = shown;
      document.dispatchEvent(new Event("visibilitychange"));
    },
  };
})()`;

/** Calls the stand-in's `name` in the page. */
const call = (page: Page, name: "made" | "asMade" | "click" | "show", arg?: unknown) =>
  page.evaluate(
    ([fn, value]) => {
      const notifications: unknown = Reflect.get(globalThis, "bazhenNotifications");
      const method: unknown = Reflect.get(Object(notifications), fn);
      return typeof method === "function" ? (method(value) as unknown) : undefined;
    },
    [name, arg] as const,
  );

/** The notifications the page has made, oldest first. */
export async function notificationsMade(page: Page): Promise<Made[]> {
  const made = await call(page, "made");
  return (Array.isArray(made) ? made : []).map((one: unknown) => ({
    title: String(Reflect.get(Object(one), "title")),
    body: String(Reflect.get(Object(one), "body")),
  }));
}

/**
 * Everything each notification was made with, as JSON: its title, every option it was given, and
 * the page's title the moment it was made.
 */
export async function notificationsAsMade(page: Page): Promise<string> {
  return String(await call(page, "asMade"));
}

/** Clicks the page's `index`th notification, as the person does on their desktop. */
export const clickNotification = (page: Page, index: number) => call(page, "click", index);

/** Shows or hides the page, as switching to another tab or window does. */
export const showPage = (page: Page, shown: boolean) => call(page, "show", shown);
