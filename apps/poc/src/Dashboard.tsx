import { useEffect, useRef, useState } from "react";
import {
  AGENT_NAME_MAX,
  AgentName,
  ModelName,
  PastSessionId,
  PermissionMode,
  type HarnessId,
  type PastSession,
  type StateSnapshot,
} from "@bazhen/protocol/web";
import { useAppKey } from "./app-keys/AppKeys.tsx";
import { stepThrough } from "./app-keys/step.ts";
import { chordFor } from "./app-keys/table.ts";
import { KeyboardShortcuts } from "./app-keys/ShortcutList.tsx";
import type { AppAction } from "./app-keys/actions.ts";
import { daemonKeys, fetchPastSessions, launchAgent, watchState } from "./api.ts";
import { AgentAttention, Inbox } from "./inbox/Inbox.tsx";
import { openNotices } from "./inbox/model.ts";
import { pageNotifier } from "./inbox/notify.ts";
import { FleetList } from "./fleet/FleetList.tsx";
import {
  agentBack,
  dashboardView,
  defaultNamePreview,
  fleetListDrawn,
  fleetOrder,
  groupFleet,
  pastChoices,
  seeAgent,
  type Selection,
} from "./fleet/model.ts";
import { ThemeNotice } from "./fleet/ThemeNotice.tsx";
import { Messages } from "./fleet/Messages.tsx";
import { Workspace } from "./fleet/Workspace.tsx";
import { AgentTasks, TaskPage, TasksView } from "./tasks/Tasks.tsx";
import { deviceStorage } from "./storage.ts";
import { watchDaemonKeys } from "./terminal/daemon-keys.ts";
import { newTerminalTheme } from "./terminal/settings.ts";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { ONE_PANE, useMediaQuery } from "./shells/layout.ts";
import { ShellPane } from "./shells/ShellPane.tsx";
import { ShellsRail } from "./shells/ShellsRail.tsx";

const messageOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The models a launch may name, and what each permission mode lets an agent do unasked, by
 * the harness that has them. */
const CHOICES: Record<
  HarnessId,
  { title: string; models: string[]; modes: [PermissionMode, string][] }
> = {
  "claude-code": {
    title: "Claude Code",
    models: ["opus", "sonnet"],
    modes: [
      ["ask", "Ask before acting"],
      ["acceptEdits", "Accept edits"],
      ["plan", "Plan only"],
    ],
  },
  codex: {
    title: "Codex",
    models: ["gpt-5.5"],
    modes: [
      ["ask", "Ask before acting"],
      ["auto", "Edit in the folder"],
      ["readOnly", "Read only"],
    ],
  },
};

const HARNESSES: HarnessId[] = ["claude-code", "codex"];

/** Each harness's model, mode and past conversation, none chosen: its own defaults, and a new
 * conversation. */
const UNCHOSEN: Record<HarnessId, { model: string; mode: string; session: string }> = {
  "claude-code": { model: "", mode: "", session: "" },
  codex: { model: "", mode: "", session: "" },
};

const NO_PAST: Record<HarnessId, PastSession[]> = { "claude-code": [], codex: [] };

/** How long the directory must stay as typed before its past conversations are read, so a
 * folder being typed isn't listed at each keystroke. */
const PAST_READ_DELAY_MS = 300;

/** The past conversations each harness has of `cwd`, read while `open` once it stops changing;
 * none for a harness whose list can't be read, which leaves its launch a new conversation. */
function usePastSessions(cwd: string, open: boolean): Record<HarnessId, PastSession[]> {
  const dir = cwd.trim();
  const [read, setRead] = useState({ dir: "", past: NO_PAST });
  useEffect(() => {
    let current = true;
    const got = (harness: HarnessId, sessions: PastSession[]) =>
      current &&
      setRead((r) => ({
        dir,
        past: { ...(r.dir === dir ? r.past : NO_PAST), [harness]: sessions },
      }));
    const reading =
      open && dir !== ""
        ? setTimeout(() => {
            for (const harness of HARNESSES) {
              fetchPastSessions(harness, dir).then(
                (r) => got(harness, r.sessions),
                () => got(harness, []),
              );
            }
          }, PAST_READ_DELAY_MS)
        : undefined;
    return () => {
      current = false;
      clearTimeout(reading);
    };
  }, [dir, open]);
  return open && read.dir === dir ? read.past : NO_PAST;
}

const AGENT_HASH = /^#\/agent\/(.+)$/;
const SHELL_HASH = /^#\/shell\/(.+)$/;
const INBOX_HASH = "#/inbox";
const TASKS_HASH = "#/tasks";
const TASK_HASH = /^#\/task\/(.+)$/;
const selectionOf = (hash: string) => AGENT_HASH.exec(hash)?.[1] ?? null;

const viewOf = (): Selection => ({
  selected: selectionOf(location.hash),
  shell: SHELL_HASH.exec(location.hash)?.[1] ?? null,
  inbox: location.hash === INBOX_HASH,
  tasks: location.hash === TASKS_HASH,
  task: TASK_HASH.exec(location.hash)?.[1] ?? null,
});

/**
 * The selected agent or shell, the inbox, the tasks or one task, kept in the URL so reload, back and a
 * pasted link keep it.
 */
function useSelection(): Selection {
  const [view, setView] = useState(viewOf);
  useEffect(() => {
    const changed = () => setView(viewOf());
    addEventListener("hashchange", changed);
    return () => removeEventListener("hashchange", changed);
  }, []);
  return view;
}

function openTask(taskId: string): void {
  location.hash = `#/task/${taskId}`;
}

function select(agentId: string | null): void {
  location.hash = agentId === null ? "" : `#/agent/${agentId}`;
}

const selectShell = (terminalId: string) => (location.hash = `#/shell/${terminalId}`);

/** The fleet in the rail and, in the centre, the selected agent's workspace or the whole fleet. */
export function Dashboard() {
  const [state, setState] = useState<StateSnapshot | null>(null);
  const selection = useSelection();
  const { selected, shell: shellId, inbox, tasks, task } = selection;
  const [showEnded, setShowEnded] = useState(false);
  const [cwd, setCwd] = useState("");
  const [name, setName] = useState("");
  const [nameInvalid, setNameInvalid] = useState(false);
  const [chosen, setChosen] = useState(UNCHOSEN);
  const [more, setMore] = useState(false);
  const past = usePastSessions(cwd, more);
  // Kept apart: every state read clears a stream error, and a refusal must outlast them.
  const [streamError, setStreamError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const failed = (e: unknown) => setActionError(messageOf(e));
  const theme = newTerminalTheme(deviceStorage);

  useEffect(() => watchDaemonKeys(daemonKeys), []);

  useEffect(() => {
    const notify = pageNotifier();
    return watchState(
      (s) => {
        setState(s);
        setStreamError(null);
        notify(s);
      },
      (e: unknown) => setStreamError(messageOf(e)),
    );
  }, []);

  const launch = (harness: HarnessId) => {
    setActionError(null);
    const asked = name.trim();
    const parsed = asked === "" ? undefined : AgentName.safeParse(asked);
    if (parsed?.success === false) {
      setNameInvalid(true);
      setActionError(parsed.error.issues[0]?.message ?? "not a name");
      return;
    }
    const { model, mode, session } = chosen[harness];
    const options = {
      name: parsed?.data,
      model: model === "" ? undefined : ModelName.parse(model),
      permissionMode: mode === "" ? undefined : PermissionMode.parse(mode),
      session: session === "" ? undefined : PastSessionId.parse(session),
    };
    void launchAgent(harness, cwd, theme, options).then((r) => {
      // The name is this agent's now; a second launch with it would be refused.
      setName("");
      setChosen(UNCHOSEN);
      select(r.agentId);
    }, failed);
  };
  const fleet = state === null ? null : groupFleet(state, showEnded);
  const agent = state?.agents.find((a) => a.id === selected);
  const shell = state?.shells.find((s) => s.id === shellId);
  const open =
    state === null
      ? 0
      : state.attention.filter((a) => a.state === "open").length + openNotices(state).length;
  const openTasks = state?.tasks.filter((t) => t.state === "open").length ?? 0;
  const opening = { onOpenTask: openTask, onOpenAgent: select, failed };
  const centre = useRef<HTMLElement>(null);
  useFocusKept(centre, location.hash);
  const rail = useRef<HTMLElement>(null);
  const view = dashboardView(selection, state?.agents ?? null);
  const onePane = useMediaQuery(ONE_PANE);
  // A phone's screen has no keyboard to hint at; its keys still work for one that has.
  const hint = (action: AppAction) => {
    const chord = onePane ? undefined : chordFor(action);
    return chord === undefined ? {} : { kbd: chord };
  };
  const [seen, setSeen] = useState({ last: selected, before: null as string | null });
  if (seeAgent(seen, selected) !== seen) setSeen(seeAgent(seen, selected));
  const order = fleet === null ? [] : fleetOrder(fleet);
  const step = (by: 1 | -1) => () => {
    const to = stepThrough(order, selected, by);
    if (to !== undefined) select(to);
  };
  const back = agentBack(seen, selected);
  useAppKey("needs-you", () => (location.hash = INBOX_HASH));
  useAppKey("tasks", () => (location.hash = TASKS_HASH));
  useAppKey("agent.previous", order.length > 0 ? step(-1) : undefined);
  useAppKey("agent.next", order.length > 0 ? step(1) : undefined);
  useAppKey("agent.last", back !== null && order.includes(back) ? () => select(back) : undefined);
  useAppKey(
    "fleet.focus",
    order.length > 0 && fleetListDrawn(view, onePane)
      ? () => {
          const row =
            rail.current?.querySelector<HTMLElement>(".fleet .agent[aria-current]") ??
            rail.current?.querySelector<HTMLElement>(".fleet .agent");
          row?.focus();
        }
      : undefined,
  );

  return (
    <>
      <form
        className="launch"
        onSubmit={(e) => {
          e.preventDefault();
          launch("claude-code");
        }}
      >
        <label>
          Directory{" "}
          <input
            value={cwd}
            onChange={(e) => {
              setCwd(e.target.value);
              // A past conversation is the folder's: another folder lists others.
              setChosen((c) => ({
                "claude-code": { ...c["claude-code"], session: "" },
                codex: { ...c.codex, session: "" },
              }));
            }}
            placeholder="/path/to/project"
          />
        </label>
        <label className="launch-name">
          Name{" "}
          <input
            value={name}
            maxLength={AGENT_NAME_MAX}
            aria-invalid={nameInvalid}
            onChange={(e) => {
              setName(e.target.value);
              setNameInvalid(false);
            }}
            placeholder={defaultNamePreview(cwd)}
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
          />
        </label>
        <Button type="submit" variant="primary">
          Launch Claude Code
        </Button>
        <Button onPress={() => launch("codex")}>Launch Codex</Button>
        <details className="launch-more" onToggle={(e) => setMore(e.currentTarget.open)}>
          <summary>More…</summary>
          {HARNESSES.map((harness) => {
            const { title, models, modes } = CHOICES[harness];
            const choose = (field: "model" | "mode" | "session", value: string) =>
              setChosen((c) => ({ ...c, [harness]: { ...c[harness], [field]: value } }));
            return (
              <fieldset key={harness}>
                <legend>{title}</legend>
                <label>
                  Model{" "}
                  <select
                    value={chosen[harness].model}
                    onChange={(e) => choose("model", e.target.value)}
                  >
                    <option value="">Its default</option>
                    {models.map((m) => (
                      <option key={m} value={m}>
                        {m}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  Permissions{" "}
                  <select
                    value={chosen[harness].mode}
                    onChange={(e) => choose("mode", e.target.value)}
                  >
                    <option value="">Its default</option>
                    {modes.map(([value, label]) => (
                      <option key={value} value={value}>
                        {label}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  Conversation{" "}
                  <select
                    value={chosen[harness].session}
                    onChange={(e) => choose("session", e.target.value)}
                  >
                    <option value="">A new one</option>
                    {pastChoices(past[harness], state?.agents ?? []).map((c) => (
                      <option key={c.value} value={c.value} disabled={c.held}>
                        {c.label}
                      </option>
                    ))}
                  </select>
                </label>
              </fieldset>
            );
          })}
        </details>
      </form>
      <div className="notices">
        {actionError !== null && (
          <p>
            <span role="alert">{actionError}</span>{" "}
            <Button variant="link" onPress={() => setActionError(null)}>
              Dismiss
            </Button>
          </p>
        )}
        {streamError !== null && <p role="status">{streamError}</p>}
        {state !== null && <ThemeNotice agents={state.agents} theme={theme} failed={failed} />}
      </div>
      <div className="dashboard" data-view={view}>
        <nav ref={rail} className="rail" aria-label="fleet">
          <div className="rail-links">
            <Button variant="quiet" onPress={() => select(null)}>
              Fleet
            </Button>
            <Button
              variant="quiet"
              {...hint("needs-you")}
              {...(inbox && { "aria-current": "page" as const })}
              onPress={() => (location.hash = INBOX_HASH)}
            >
              {open > 0 ? `Inbox (${open})` : "Inbox"}
            </Button>
            <Button
              variant="quiet"
              {...hint("tasks")}
              {...((tasks || task !== null) && { "aria-current": "page" as const })}
              onPress={() => (location.hash = TASKS_HASH)}
            >
              {openTasks > 0 ? `Tasks (${openTasks})` : "Tasks"}
            </Button>
            <KeyboardShortcuts onePane={onePane} />
          </div>
          <span className="visually-hidden" aria-live="polite">
            {open === 1 ? "1 item needs you" : `${open} items need you`}
          </span>
          <div className="rail-lists">
            {fleet !== null && (
              <FleetList
                fleet={fleet}
                label="agents"
                selected={selected}
                onSelect={select}
                compact
                shells={state?.shells ?? []}
              />
            )}
            {fleet !== null && (showEnded || fleet.hidden > 0) && (
              <Button variant="link" onPress={() => setShowEnded(!showEnded)}>
                {showEnded ? "Hide ended agents" : `Show ended agents (${fleet.hidden})`}
              </Button>
            )}
            {state !== null && (
              <ShellsRail
                shells={state.shells}
                selected={shellId}
                onSelect={selectShell}
                failed={failed}
              />
            )}
          </div>
        </nav>
        <section ref={centre} className="centre" tabIndex={-1}>
          {inbox && state !== null ? (
            <Inbox state={state} onOpen={select} failed={failed} />
          ) : tasks && state !== null ? (
            <TasksView state={state} {...opening} />
          ) : task !== null && state !== null ? (
            <TaskPage key={task} state={state} taskId={task} {...opening} />
          ) : agent !== undefined && state !== null ? (
            <Workspace
              key={agent.id}
              agent={agent}
              shells={state.shells}
              failed={failed}
              about={
                <>
                  <AgentAttention
                    state={state}
                    agentId={agent.id}
                    onOpen={select}
                    failed={failed}
                  />
                  <AgentTasks
                    state={state}
                    agentId={agent.id}
                    onOpenTask={openTask}
                    onOpenAgent={select}
                  />
                </>
              }
              messages={<Messages state={state} agentId={agent.id} />}
            />
          ) : selected !== null && state === null ? (
            <p role="status">Reading the agent…</p>
          ) : shell !== undefined ? (
            <ShellPane key={shell.id} shell={shell} onRestarted={selectShell} failed={failed} />
          ) : shellId !== null && state !== null ? (
            <section aria-label="shell" className="gone">
              <p>This shell is no longer open.</p>
              <Button variant="link" onPress={() => select(null)}>
                Back to the fleet
              </Button>
            </section>
          ) : (
            fleet !== null && (
              <FleetList
                fleet={fleet}
                label="fleet overview"
                selected={null}
                onSelect={select}
                compact={false}
                shells={state?.shells ?? []}
              />
            )
          )}
        </section>
      </div>
    </>
  );
}

/**
 * Moves focus to `pane` when what is shown changes and leaves focus nowhere: on a page the user
 * left, or on a control no longer shown, as the fleet's list is once a phone opens one of its
 * agents. Focus left on the page body would put the next Tab back at the top.
 */
function useFocusKept(pane: { readonly current: HTMLElement | null }, shown: string): void {
  const before = useRef(shown);
  useEffect(() => {
    if (before.current === shown) return;
    before.current = shown;
    const active = document.activeElement;
    const lost = !(active instanceof HTMLElement) || active === document.body;
    if (lost || !active.checkVisibility()) pane.current?.focus({ preventScroll: true });
  }, [pane, shown]);
}
