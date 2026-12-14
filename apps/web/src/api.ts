import {
  AgentCommandResponse,
  AssignTaskResponse,
  CreateTaskResponse,
  TaskCommandResponse,
  TaskDetail,
  type Role,
  type TaskOutcome,
  AnswerAttentionResponse,
  DismissAttentionResponse,
  DismissNoticeResponse,
  ErrorResponse,
  KeysResponse,
  ReplyAttentionResponse,
  ResendAttentionResponse,
  EventFrame,
  LaunchAgentResponse,
  PairResponse,
  PastSessionsResponse,
  VISIBILITY_HEARTBEAT_MS,
  type ClientEventFrame,
  SendMessageResponse,
  ShellCommandResponse,
  StateSnapshot,
  type ApprovalDecision,
  type BusyShell,
  type HarnessId,
  type ModelName,
  type PastSessionId,
  type PermissionMode,
  type Signal,
} from "@bazhen/protocol/web";
import pageProtocol from "virtual:bazhen/protocol-id";
import { isAnotherBuild } from "./build.ts";
import { daemonKeysStore, type DaemonKeys } from "./terminal/daemon-keys.ts";
import type { StartTheme } from "./terminal/settings.ts";

/** The protocol this page was built for. */
export const PAGE_PROTOCOL: string = pageProtocol;

const unpairedListeners = new Set<() => void>();
const anotherBuildListeners = new Set<() => void>();

/**
 * Calls `listener` whenever the daemon answers that this browser isn't paired: never was, or was
 * revoked or left unused too long. Answers a function that stops it.
 */
export function onUnpaired(listener: () => void): () => void {
  unpairedListeners.add(listener);
  return () => unpairedListeners.delete(listener);
}

/** `res`, after telling the listeners when it says this browser must pair. */
export function noticeUnpaired(res: Response): Response {
  if (res.status === 401) for (const listener of unpairedListeners) listener();
  return res;
}

/**
 * Calls `listener` whenever the daemon turns out to be another build than this page's, as after an
 * upgrade restarts it while the page stays open. Answers a function that stops it.
 */
export function onAnotherBuild(listener: () => void): () => void {
  anotherBuildListeners.add(listener);
  return () => anotherBuildListeners.delete(listener);
}

/** Asks the daemon which protocol it speaks, and tells the listeners when it isn't this page's. */
export async function checkBuild(): Promise<void> {
  const res = noticeUnpaired(await fetch("/v1/health"));
  if (!res.ok) return;
  if (isAnotherBuild(await res.json(), PAGE_PROTOCOL)) {
    for (const listener of anotherBuildListeners) listener();
  }
}

/** The daemon's state, validated as it arrives. */
export async function fetchState(): Promise<StateSnapshot> {
  const res = noticeUnpaired(await fetch("/v1/state"));
  if (!res.ok) throw new Error(`daemon answered ${res.status}`);
  return StateSnapshot.parse(await res.json());
}

/** The user's key bindings from the daemon's keys.toml, validated as they arrive. */
export async function fetchKeys(): Promise<KeysResponse> {
  const res = noticeUnpaired(await fetch("/v1/keys"));
  if (!res.ok) throw new Error(`daemon answered ${res.status}`);
  return KeysResponse.parse(await res.json());
}

/** The page's one copy of the daemon's key bindings. */
export const daemonKeys: DaemonKeys = daemonKeysStore(fetchKeys);

const MAX_RETRY_MS = 30_000;

/**
 * Hands `apply` the daemon's state, then a fresh read whenever the event stream says something
 * changed. A dropped or reset stream is reopened from the state last read, waiting longer after
 * each failure in a row. Answers a function that stops it.
 */
export function watchState(
  apply: (state: StateSnapshot) => void,
  failed: (err: unknown) => void,
): () => void {
  let stopped = false;
  let reading: Promise<StateSnapshot> | undefined;
  let again = false;
  let socket: WebSocket | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let delay = 0;

  // One read at a time; events that arrive during it are covered by one more read after it.
  const read = (): Promise<StateSnapshot> => {
    if (reading !== undefined) {
      again = true;
      return reading;
    }
    reading = (async () => {
      try {
        let latest: StateSnapshot;
        do {
          again = false;
          latest = await fetchState();
          if (!stopped) apply(latest);
        } while (again);
        return latest;
      } finally {
        reading = undefined;
      }
    })();
    return reading;
  };
  const retry = () => {
    if (stopped) return;
    delay = Math.min(MAX_RETRY_MS, delay * 2 || 500);
    timer = setTimeout(start, delay);
  };
  const open = (latest: StateSnapshot) => {
    if (stopped) return;
    const query = new URLSearchParams({
      epoch: latest.epoch,
      after: String(latest.eventId),
    });
    const ws = new WebSocket(`${location.origin.replace(/^http/, "ws")}/v1/events?${query}`);
    socket = ws;
    let state: "connecting" | "open" | "reset" = "connecting";
    // Whether this page is in sight, so the host's desktop notifications wait while it is.
    const sendVisibility = () => {
      const frame: ClientEventFrame = {
        type: "visibility",
        visible: document.visibilityState === "visible",
      };
      if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify(frame));
    };
    const heartbeat = setInterval(() => {
      if (document.visibilityState === "visible") sendVisibility();
    }, VISIBILITY_HEARTBEAT_MS);
    document.addEventListener("visibilitychange", sendVisibility);
    ws.addEventListener("open", () => {
      state = "open";
      sendVisibility();
      // A daemon restarted since the last stream may be an upgrade this page can't talk to.
      checkBuild().catch(failed);
    });
    ws.addEventListener("message", (message) => {
      const frame = EventFrame.safeParse(JSON.parse(String(message.data)));
      // The close that follows a reset reads the state again. Anything else is a change, an event
      // type this client doesn't know included.
      if (frame.success && frame.data.type === "reset") state = "reset";
      else read().catch(failed);
    });
    ws.addEventListener("close", () => {
      clearInterval(heartbeat);
      document.removeEventListener("visibilitychange", sendVisibility);
      // A stream that was healthy, as before a daemon restart, reconnects at once. A browser
      // isn't told why an upgrade was refused, so a refusal is shown rather than retried unseen.
      if (state === "open") delay = 0;
      if (state === "connecting") failed(new Error("the daemon refused the event stream"));
      retry();
    });
  };
  const start = () =>
    read().then(open, (err: unknown) => {
      // A state this page can't read may come from a daemon of another build.
      checkBuild().catch(() => undefined);
      failed(err);
      retry();
    });

  void start();
  return () => {
    stopped = true;
    clearTimeout(timer);
    socket?.close();
  };
}

/** A mutation, with a fresh key per click so a retried request acts once. */
async function act(path: string, body: object): Promise<unknown> {
  const res = noticeUnpaired(
    await fetch(path, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ idempotencyKey: crypto.randomUUID(), ...body }),
    }),
  );
  const text = await res.text();
  if (!res.ok) throw refusal(res.status, text);
  return JSON.parse(text);
}

/** A request the daemon refused, with its code where it gave one. */
export class Refused extends Error {
  readonly code: ErrorResponse["error"] | null;
  /** With `busy`: the shells a close would end with a program in each. */
  readonly busy: readonly BusyShell[];

  constructor(
    code: ErrorResponse["error"] | null,
    message: string,
    busy: readonly BusyShell[] = [],
  ) {
    super(message);
    this.code = code;
    this.busy = busy;
  }
}

/** What the daemon said when it refused, in its own words, or the status if it said nothing. */
function refusal(status: number, text: string): Refused {
  try {
    const { error, message, busy } = ErrorResponse.parse(JSON.parse(text));
    return new Refused(error, message, busy);
  } catch {
    return new Refused(null, `the daemon refused the request (${status})`);
  }
}

/** Trades a code `bazhen devices pair` printed for this browser's device cookie, which the daemon sets. */
export async function pairDevice(code: string, name: string): Promise<PairResponse> {
  const res = await fetch("/v1/pairing", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, ...(name.trim() === "" ? {} : { name }) }),
  });
  const text = await res.text();
  if (!res.ok) throw refusal(res.status, text);
  return PairResponse.parse(JSON.parse(text));
}

/** What a launch may name beyond its harness and directory; each left out is the default. */
export interface LaunchOptions {
  name?: string | undefined;
  model?: ModelName | undefined;
  permissionMode?: PermissionMode | undefined;
  session?: PastSessionId | undefined;
}

/**
 * `theme` is the terminal set the agent's TUI is started for, as this device's setting names it.
 * Without a `name`, the daemon gives the project's next default; without a model or permission
 * mode, the harness keeps the user's own.
 */
export const launchAgent = async (
  harness: HarnessId,
  cwd: string,
  theme: StartTheme,
  { name, model, permissionMode, session }: LaunchOptions = {},
) =>
  LaunchAgentResponse.parse(
    await act("/v1/agents", {
      harness,
      cwd,
      theme,
      ...(name === undefined ? {} : { name }),
      ...(model === undefined ? {} : { model }),
      ...(permissionMode === undefined ? {} : { permissionMode }),
      ...(session === undefined ? {} : { session }),
    }),
  );

/** The past conversations `harness` has of the folder `cwd`, newest first. */
export async function fetchPastSessions(
  harness: HarnessId,
  cwd: string,
): Promise<PastSessionsResponse> {
  const res = noticeUnpaired(
    await fetch(`/v1/harnesses/${harness}/sessions?cwd=${encodeURIComponent(cwd)}`),
  );
  const text = await res.text();
  if (!res.ok) throw refusal(res.status, text);
  return PastSessionsResponse.parse(JSON.parse(text));
}

/** By id, never by name: once a rename lands, a retry by the old name finds no agent. */
export const renameAgent = async (agentId: string, name: string) =>
  AgentCommandResponse.parse(await act(`/v1/agents/${agentId}/rename`, { name }));

export const sendMessage = async (agentId: string, body: string) =>
  SendMessageResponse.parse(await act(`/v1/agents/${agentId}/messages`, { body }));

export const answer = async (attentionId: string, decision: ApprovalDecision) =>
  AnswerAttentionResponse.parse(await act(`/v1/attention/${attentionId}/answer`, { decision }));

/** A reply to an item: its question's answer, or mail to its agent. */
export const reply = async (attentionId: string, body: string) =>
  ReplyAttentionResponse.parse(await act(`/v1/attention/${attentionId}/reply`, { body }));

/** Sends an undelivered message's own text again, as a new message. */
export const resend = async (attentionId: string) =>
  ResendAttentionResponse.parse(await act(`/v1/attention/${attentionId}/resend`, {}));

export const dismiss = async (attentionId: string) =>
  DismissAttentionResponse.parse(await act(`/v1/attention/${attentionId}/dismiss`, {}));

export const dismissNotice = async (noticeId: string) =>
  DismissNoticeResponse.parse(await act(`/v1/notices/${noticeId}/dismiss`, {}));

/**
 * Names the generation the UI saw, so a command meant for an earlier incarnation is refused. Its
 * linked shells close with it, but for `keepShells`; one running a program is refused as busy
 * unless `confirmedBusy` names that program, as the user was shown it.
 */
export const closeAgent = async (
  agentId: string,
  generation: number,
  shells: { keepShells?: string[]; confirmedBusy?: BusyShell[] } = {},
) =>
  AgentCommandResponse.parse(await act(`/v1/agents/${agentId}/close`, { generation, ...shells }));

/** Signals a running agent's process, at the generation the UI saw. */
export const signalAgent = async (agentId: string, generation: number, signal: Signal) =>
  AgentCommandResponse.parse(await act(`/v1/agents/${agentId}/signal`, { generation, signal }));

/** Records a closing agent closed without ending anything, once a close came back unconfirmed. */
export const forceCloseAgent = async (agentId: string, generation: number) =>
  AgentCommandResponse.parse(await act(`/v1/agents/${agentId}/close`, { generation, force: true }));

/**
 * Starts a lost agent again on a new terminal, in `theme`. `fresh` starts a new harness session,
 * for an agent whose own can't be resumed; only the user's explicit choice sends it.
 */
export const relaunchAgent = async (
  agentId: string,
  generation: number,
  theme: StartTheme,
  fresh: boolean,
) =>
  AgentCommandResponse.parse(
    await act(`/v1/agents/${agentId}/relaunch`, { generation, theme, fresh }),
  );

export const respawnAgent = async (agentId: string, generation: number, theme: StartTheme) =>
  AgentCommandResponse.parse(await act(`/v1/agents/${agentId}/respawn`, { generation, theme }));

/** A new task for the human; assigning it in the same request mails the agent its brief. */
export const createTask = async (
  title: string,
  brief: string,
  assign?: { agentId: string; role: Role },
) =>
  CreateTaskResponse.parse(
    await act("/v1/tasks", { title, brief, ...(assign === undefined ? {} : { assign }) }),
  );

/** A task in full: its brief, note, every assignment it has had, and its subtasks. */
export async function fetchTask(taskId: string): Promise<TaskDetail> {
  const res = noticeUnpaired(await fetch(`/v1/tasks/${encodeURIComponent(taskId)}`));
  const text = await res.text();
  if (!res.ok) throw refusal(res.status, text);
  return TaskDetail.parse(JSON.parse(text));
}

export const assignTask = async (taskId: string, agentId: string, role: Role) =>
  AssignTaskResponse.parse(
    await act(`/v1/tasks/${encodeURIComponent(taskId)}/assign`, { agentId, role }),
  );

export const unassignTask = async (taskId: string, assignmentId: string) =>
  TaskCommandResponse.parse(
    await act(`/v1/tasks/${encodeURIComponent(taskId)}/unassign`, { assignmentId }),
  );

/** Marks the task done or cancelled; `cascade` cancels its open subtasks with it. */
export const finishTask = async (taskId: string, outcome: TaskOutcome, cascade: boolean) =>
  TaskCommandResponse.parse(
    await act(`/v1/tasks/${encodeURIComponent(taskId)}/finish`, {
      outcome,
      ...(cascade ? { cascade } : {}),
    }),
  );

/** A shell beside an agent, in its directory, or standalone in `cwd`; drawn in `theme`. */
export const openShell = async (
  where: { linkedAgentId: string } | { cwd: string },
  theme: StartTheme,
) => ShellCommandResponse.parse(await act("/v1/shells", { ...where, theme }));

const shellCommand = async (terminalId: string, command: string, body: object) =>
  ShellCommandResponse.parse(await act(`/v1/shells/${terminalId}/${command}`, body));

/** Refused as `busy` while a program runs in it, unless it is `confirmedProgram`. */
export const closeShell = (terminalId: string, generation: number, confirmedProgram?: string) =>
  shellCommand(terminalId, "close", {
    generation,
    ...(confirmedProgram !== undefined && { confirmedProgram }),
  });

/**
 * A new shell in a lost one's directory; the answer names the new one. With `retype`, the lost
 * shell's last line is typed at the new one's prompt, without Enter.
 */
export const restartShell = (terminalId: string, generation: number, retype = false) =>
  shellCommand(terminalId, "restart", { generation, ...(retype && { retype: true }) });

export const renameShell = (terminalId: string, name: string | null) =>
  shellCommand(terminalId, "rename", { name });

export const unlinkShell = (terminalId: string, generation: number) =>
  shellCommand(terminalId, "unlink", { generation });
