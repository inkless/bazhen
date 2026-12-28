import type { BusyShell } from "@bazhen/protocol/web";
import { createElement, useCallback, useEffect, useRef, useState } from "react";
import { failedFor, stillClosing, useToast } from "../../shell/toasts.tsx";
import {
  type AgentCard,
  type SeenAgent,
  type SeenLauncher,
  type ShellRow,
  useAgentActions,
} from "../../subjects/agent.ts";
import { AgentLabel, agentLabel } from "../../subjects/agent-name.tsx";
import { refusalOf } from "../../subjects/refusal.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import type { CloseRequest } from "./CloseAgent.tsx";
import { useRenameAgent } from "./rename-request.ts";

type Commanded = Pick<AgentCard, "id" | "name" | "project" | "state" | "generation">;

/** Where an agent stands: a command that landed has moved it once this changes. */
const placeOf = ({ state, generation }: Commanded) => `${state}:${generation}`;

/** The programs refused closes found, and the rows of its shells as the last one was refused. */
type Found = { generation: number | null; busy: readonly BusyShell[]; rows: readonly ShellRow[] };

/** What was found in a shell stands until its row changes; one the view doesn't list has no row. */
const standing = ({ busy, rows }: Found, now: readonly ShellRow[]) =>
  busy.filter(
    ({ terminalId }) =>
      rows.find((row) => row.id === terminalId) === now.find((row) => row.id === terminalId),
  );

/** What is asked of the agent, by the name its button has, under a key a try again repeats. */
type Command = {
  label: string;
  key: string;
  run: (key: string) => Promise<void>;
  /** It would be refused if it stops something, which the person wasn't asked about. */
  isUnasked: boolean;
};

/**
 * Commands one agent, once at a time: `pending` lasts until the agent has moved, as a second press
 * before then would name the generation the first one replaced. A refusal is said in a toast, with
 * a try again under the same key; it outlives the panel, which may be put away meanwhile. A close
 * that stands, though it couldn't be finished yet, is said as that, with nothing to try. A close
 * refused for programs the person wasn't shown has no try again, as it would be refused again:
 * `found` has them, for the next close to show and confirm. Neither has a start refused as its
 * launcher wasn't as the person saw it: `onLauncherChanged` is told, to read it and show it again.
 * A restart refused as the agent went to work since is no failure while the panel stands:
 * `restartRefused` has it asked there.
 */
export function useAgentCommands(
  agent: Commanded,
  shells: readonly ShellRow[],
  onLauncherChanged: () => void,
) {
  const actions = useAgentActions();
  const rename = useRenameAgent();
  const { show, close } = useToast();
  const [sent, setSent] = useState<{ from: string; state: "flying" | "landed" } | null>(null);
  const [unconfirmed, setUnconfirmed] = useState<number | null>(null);
  const [found, setFound] = useState<Found | null>(null);
  const [refused, setRefused] = useState<string | null>(null);
  const isShown = useRef(false);
  const flying = useRef(false);
  const said = useRef<string | null>(null);
  const latest = useRef({ agent, shells, onLauncherChanged });
  useEffect(() => {
    latest.current = { agent, shells, onLauncherChanged };
  }, [agent, shells, onLauncherChanged]);

  useEffect(() => {
    isShown.current = true;
    return () => {
      isShown.current = false;
    };
  }, []);

  const begin = useCallback(
    function start(command: Command) {
      if (flying.current) return;
      flying.current = true;
      if (said.current !== null) close(said.current);
      said.current = null;
      const { generation } = latest.current.agent;
      const label = agentLabel(latest.current.agent, false);
      const whom = createElement(AgentLabel, { label });
      const failed = failedFor(command.label, whom);
      const from = placeOf(latest.current.agent);
      setSent({ from, state: "flying" });
      command.run(command.key).then(
        () => {
          flying.current = false;
          setSent({ from, state: "landed" });
        },
        (error: unknown) => {
          flying.current = false;
          setSent(null);
          const { code, busy, closing } = refusalOf(error);
          if (code === "server_unconfirmed") setUnconfirmed(generation);
          if (closing !== null) {
            said.current = show(...stillClosing(whom, closing));
            return;
          }
          if (code === "busy" && busy.length > 0) {
            const rows = latest.current.shells;
            // Those found before stay: the daemon names only the ones a close didn't confirm.
            setFound((was) => {
              const before = was?.generation === generation ? standing(was, rows) : [];
              const others = before.filter(
                (b) => !busy.some(({ terminalId }) => terminalId === b.terminalId),
              );
              return { generation, busy: [...others, ...busy], rows };
            });
            const programs = busy.map(({ program }) => program).join(", ");
            said.current = show(failed, {
              failure: true,
              detail: `Running in its shells: ${programs}. ${command.label} it again to end them too.`,
            });
            return;
          }
          if (code === "launcher_changed") {
            latest.current.onLauncherChanged();
            said.current = show(failed, {
              failure: true,
              detail: failureOf(error),
            });
            return;
          }
          if (code === "busy" && command.isUnasked) {
            if (isShown.current && placeOf(latest.current.agent) === from) {
              setRefused(from);
              return;
            }
            said.current = show(failed, {
              failure: true,
              detail: "It is at work, or may be. Restart it again to stop what it is doing.",
            });
            return;
          }
          said.current = show(failed, {
            failure: true,
            detail: failureOf(error),
            action: { label: "Try again", onAction: () => start(command) },
          });
        },
      );
    },
    [show, close],
  );

  const command = (
    label: string,
    run: (seen: SeenAgent, key: string) => Promise<void>,
    isUnasked = false,
  ) => {
    const { id, generation } = agent;
    if (generation === null) return;
    begin({ label, key: actions.newKey(), run: (key) => run({ id, generation }, key), isUnasked });
  };

  return {
    pending: sent !== null && (sent.state === "flying" || sent.from === placeOf(agent)),
    closeUnconfirmed: unconfirmed !== null && unconfirmed === agent.generation,
    found: found !== null && found.generation === agent.generation ? standing(found, shells) : [],
    restartRefused: refused === placeOf(agent),
    onRename: (name: string) => rename(agent.id, agentLabel(agent, false), name),
    onRespawn: (launcher: SeenLauncher) =>
      command("Respawn", (seen, key) => actions.respawn(seen, launcher, key)),
    onRestart: (launcher: SeenLauncher, confirmed: boolean) =>
      command(
        "Restart",
        (seen, key) => actions.restart(seen, launcher, confirmed, key),
        !confirmed,
      ),
    onRestartAnswered: () => setRefused(null),
    onRelaunch: (launcher: SeenLauncher, fresh: boolean) =>
      command("Relaunch", (seen, key) => actions.relaunch(seen, launcher, fresh, key)),
    onClose: (request: CloseRequest) =>
      command(agent.state === "lost" ? "Remove" : "Close", (seen, key) =>
        actions.close(seen, request, key),
      ),
    onForceClose: () => command("Force close", (seen, key) => actions.forceClose(seen, key)),
  };
}
