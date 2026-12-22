import { BusyShell } from "@bazhen/protocol/web";
import { useCallback, useEffect, useRef, useState } from "react";
import { useToast } from "../../shell/toasts.tsx";
import {
  type AgentCard,
  type SeenAgent,
  type ShellRow,
  useAgentActions,
} from "../../subjects/agent.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import type { CloseRequest } from "./CloseAgent.tsx";

type Commanded = Pick<AgentCard, "id" | "name" | "state" | "generation">;

/** Where an agent stands: a command that landed has moved it once this changes. */
const placeOf = ({ state, generation }: Commanded) => `${state}:${generation}`;

const BusyShells = BusyShell.array();

/** What a refusal is acted on by: the daemon's code, and the programs a `busy` one found running. */
function refusalOf(error: unknown): { code: unknown; busy: readonly BusyShell[] } {
  const problem: unknown = Reflect.get(Object(error), "problem");
  const busy = BusyShells.safeParse(Reflect.get(Object(problem), "busy"));
  return { code: Reflect.get(Object(problem), "code"), busy: busy.success ? busy.data : [] };
}

/** The programs refused closes found, and the rows of its shells as the last one was refused. */
type Found = { generation: number | null; busy: readonly BusyShell[]; rows: readonly ShellRow[] };

/** What was found in a shell stands until its row changes; one the view doesn't list has no row. */
const standing = ({ busy, rows }: Found, now: readonly ShellRow[]) =>
  busy.filter(
    ({ terminalId }) =>
      rows.find((row) => row.id === terminalId) === now.find((row) => row.id === terminalId),
  );

/** What is asked of the agent, by the name its button has, under a key a try again repeats. */
type Command = { label: string; key: string; run: (key: string) => Promise<void> };

/**
 * Commands one agent, once at a time: `pending` lasts until the agent has moved, as a second press
 * before then would name the generation the first one replaced. A refusal is said in a toast, with
 * a try again under the same key; it outlives the panel, which may be put away meanwhile. A close
 * refused for programs the person wasn't shown has no try again, as it would be refused again:
 * `found` has them, for the next close to show and confirm.
 */
export function useAgentCommands(agent: Commanded, shells: readonly ShellRow[]) {
  const actions = useAgentActions();
  const { show, close } = useToast();
  const [sent, setSent] = useState<{ from: string; state: "flying" | "landed" } | null>(null);
  const [unconfirmed, setUnconfirmed] = useState<number | null>(null);
  const [found, setFound] = useState<Found | null>(null);
  const flying = useRef(false);
  const said = useRef<string | null>(null);
  const latest = useRef({ agent, shells });
  useEffect(() => {
    latest.current = { agent, shells };
  }, [agent, shells]);

  const begin = useCallback(
    function start(command: Command) {
      if (flying.current) return;
      flying.current = true;
      if (said.current !== null) close(said.current);
      said.current = null;
      const { name, generation } = latest.current.agent;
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
          const { code, busy } = refusalOf(error);
          if (code === "server_unconfirmed") setUnconfirmed(generation);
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
            said.current = show(`${command.label} didn't go through for ${name}.`, {
              failure: true,
              detail: `Running in its shells: ${programs}. ${command.label} it again to end them too.`,
            });
            return;
          }
          said.current = show(`${command.label} didn't go through for ${name}.`, {
            failure: true,
            detail: failureOf(error),
            action: { label: "Try again", onAction: () => start(command) },
          });
        },
      );
    },
    [show, close],
  );

  const command = (label: string, run: (seen: SeenAgent, key: string) => Promise<void>) => {
    const { id, generation } = agent;
    if (generation === null) return;
    begin({ label, key: actions.newKey(), run: (key) => run({ id, generation }, key) });
  };

  /** Gives why the name is refused, for its field to say; any other failure is a toast. */
  const onRename = async (name: string): Promise<string | null> => {
    try {
      await actions.rename(agent.id, name, actions.newKey());
      return null;
    } catch (error) {
      if (refusalOf(error).code === "conflict") return failureOf(error);
      show(`Rename didn't go through for ${agent.name}.`, {
        failure: true,
        detail: failureOf(error),
      });
      throw error;
    }
  };

  return {
    pending: sent !== null && (sent.state === "flying" || sent.from === placeOf(agent)),
    closeUnconfirmed: unconfirmed !== null && unconfirmed === agent.generation,
    found: found !== null && found.generation === agent.generation ? standing(found, shells) : [],
    onRename,
    onRespawn: () => command("Respawn", (seen, key) => actions.respawn(seen, key)),
    onRelaunch: (fresh: boolean) =>
      command("Relaunch", (seen, key) => actions.relaunch(seen, fresh, key)),
    onClose: (request: CloseRequest) =>
      command(agent.state === "lost" ? "Remove" : "Close", (seen, key) =>
        actions.close(seen, request, key),
      ),
    onForceClose: () => command("Force close", (seen, key) => actions.forceClose(seen, key)),
  };
}
