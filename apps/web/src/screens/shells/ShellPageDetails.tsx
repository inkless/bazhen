import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useRef } from "react";
import { useToast } from "../../shell/toasts.tsx";
import { refusalOf } from "../../subjects/refusal.ts";
import { type ShellRow, useShell, useShellActions } from "../../subjects/shells.ts";
import { useClock } from "../live.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { ShellDetails, type ShellDetailsProps } from "./ShellDetails.tsx";

const TICK_MS = 30_000;

type Props = {
  id: string;
  /** Pins the clock how long it has been open is counted to. */
  now?: number;
};

/** The Details of the shell `id` names, live: each shell's are its own, a name half typed too. */
export const ShellPageDetails = (props: Props) => <OneShell key={props.id} {...props} />;

/** The row as Details reads it. The view gives an agent's id alone, so its link says whose it is. */
const detailsOf = (row: ShellRow): ShellDetailsProps["shell"] => ({
  ...row,
  program: row.foreground?.command ?? null,
  agent:
    row.linkedAgentId === null
      ? null
      : { id: row.linkedAgentId, label: "The agent it was opened beside" },
});

function OneShell({ id, now }: Props) {
  const live = useShell(id);
  const clock = useClock(TICK_MS, now);
  const actions = useShellActions();
  const { show, close: closeToast } = useToast();
  const said = useRef<string>(undefined);
  if (live.status === "loading") return <Skeleton label="Loading the shell's details" />;
  // The page beside this says why there is no shell.
  if (!live.data) return <EmptyState title="No details to show." />;
  const row = live.data;
  /** Runs `act`; a failure `answers` has nothing for is said in a toast until the next try. */
  const attempt = async (
    what: string,
    act: () => Promise<void>,
    answers: (error: unknown) => { answer: string | null } | undefined,
  ) => {
    if (said.current !== undefined) closeToast(said.current);
    try {
      await act();
      return null;
    } catch (error) {
      const known = answers(error);
      if (known !== undefined) return known.answer;
      said.current = show(`${what} didn't go through for ${row.label}.`, {
        failure: true,
        detail: failureOf(error),
      });
      throw error;
    }
  };
  return (
    <ShellDetails
      shell={detailsOf(row)}
      now={clock}
      onRename={(name) =>
        attempt(
          "Rename",
          () => actions.rename(row, actions.newKey(), name),
          (error) =>
            refusalOf(error).code === "invalid_request" ? { answer: failureOf(error) } : undefined,
        )
      }
      onClose={(confirmed) =>
        attempt(
          "Close",
          () => actions.close(row, actions.newKey(), { confirmed }),
          (error) => {
            const { code, busy } = refusalOf(error);
            // Taken, though nothing yet proves the shell ended: its row goes on to say so.
            if (code === "server_unconfirmed") return { answer: null };
            const program = busy.find((shell) => shell.terminalId === id)?.program;
            return code === "busy" && program !== undefined ? { answer: program } : undefined;
          },
        )
      }
    />
  );
}
